use chrono::Utc;
use serde::{Deserialize, Serialize};
use sqlx::{sqlite::SqlitePoolOptions, Row, SqlitePool, Transaction};
use std::{collections::HashSet, path::PathBuf, str::FromStr};
use thiserror::Error;
use uuid::Uuid;

#[derive(Clone)]
pub struct KanbanDb {
    pool: SqlitePool,
}

#[derive(Debug, Clone, Copy, Deserialize, Eq, PartialEq, Serialize)]
#[serde(rename_all = "lowercase")]
pub enum CardStatus {
    Todo,
    Doing,
    Done,
}

impl CardStatus {
    pub fn as_str(self) -> &'static str {
        match self {
            Self::Todo => "todo",
            Self::Doing => "doing",
            Self::Done => "done",
        }
    }
}

impl FromStr for CardStatus {
    type Err = KanbanError;

    fn from_str(value: &str) -> Result<Self, Self::Err> {
        match value {
            "todo" => Ok(Self::Todo),
            "doing" => Ok(Self::Doing),
            "done" => Ok(Self::Done),
            other => Err(KanbanError::InvalidStatus(other.to_string())),
        }
    }
}

#[derive(Debug, Clone, Deserialize, Serialize)]
pub struct Card {
    pub id: String,
    pub title: String,
    pub description: Option<String>,
    pub status: CardStatus,
    pub position: i64,
    pub depends_on_ids: Vec<String>,
    pub blocked_by_ids: Vec<String>,
    pub created_at: String,
    pub updated_at: String,
}

#[derive(Debug, Clone, Deserialize, Serialize)]
pub struct CreateCard {
    pub title: String,
    pub description: Option<String>,
    pub status: Option<CardStatus>,
}

#[derive(Debug, Clone, Deserialize, Serialize)]
pub struct UpdateCard {
    pub title: Option<String>,
    pub description: Option<String>,
    pub status: Option<CardStatus>,
}

#[derive(Debug, Error)]
pub enum KanbanError {
    #[error("card title cannot be empty")]
    EmptyTitle,
    #[error("invalid status: {0}")]
    InvalidStatus(String),
    #[error("card not found: {0}")]
    CardNotFound(String),
    #[error("card cannot depend on itself")]
    SelfDependency,
    #[error("dependency would create a cycle")]
    DependencyCycle,
    #[error("database error: {0}")]
    Database(#[from] sqlx::Error),
    #[error("io error: {0}")]
    Io(#[from] std::io::Error),
}

impl Serialize for KanbanError {
    fn serialize<S>(&self, serializer: S) -> Result<S::Ok, S::Error>
    where
        S: serde::Serializer,
    {
        serializer.serialize_str(&self.to_string())
    }
}

impl KanbanDb {
    pub async fn connect(path: PathBuf) -> Result<Self, KanbanError> {
        if let Some(parent) = path.parent() {
            std::fs::create_dir_all(parent)?;
        }

        let url = format!("sqlite://{}?mode=rwc", path.to_string_lossy());
        let pool = SqlitePoolOptions::new()
            .max_connections(5)
            .connect(&url)
            .await?;
        sqlx::query("PRAGMA foreign_keys = ON")
            .execute(&pool)
            .await?;
        let db = Self { pool };
        db.migrate().await?;
        Ok(db)
    }

    pub async fn connect_in_memory() -> Result<Self, KanbanError> {
        let pool = SqlitePoolOptions::new()
            .max_connections(1)
            .connect("sqlite::memory:")
            .await?;
        sqlx::query("PRAGMA foreign_keys = ON")
            .execute(&pool)
            .await?;
        let db = Self { pool };
        db.migrate().await?;
        Ok(db)
    }

    async fn migrate(&self) -> Result<(), KanbanError> {
        sqlx::query(
            r#"
            CREATE TABLE IF NOT EXISTS cards (
                id TEXT PRIMARY KEY NOT NULL,
                title TEXT NOT NULL,
                description TEXT,
                status TEXT NOT NULL CHECK (status IN ('todo', 'doing', 'done')),
                position INTEGER NOT NULL,
                created_at TEXT NOT NULL,
                updated_at TEXT NOT NULL
            )
            "#,
        )
        .execute(&self.pool)
        .await?;

        sqlx::query(
            "CREATE INDEX IF NOT EXISTS idx_cards_status_position ON cards(status, position)",
        )
        .execute(&self.pool)
        .await?;

        sqlx::query(
            r#"
            CREATE TABLE IF NOT EXISTS card_dependencies (
                card_id TEXT NOT NULL,
                depends_on_card_id TEXT NOT NULL,
                PRIMARY KEY (card_id, depends_on_card_id),
                CHECK (card_id <> depends_on_card_id),
                FOREIGN KEY (card_id) REFERENCES cards(id) ON DELETE CASCADE,
                FOREIGN KEY (depends_on_card_id) REFERENCES cards(id) ON DELETE CASCADE
            )
            "#,
        )
        .execute(&self.pool)
        .await?;

        sqlx::query(
            "CREATE INDEX IF NOT EXISTS idx_card_dependencies_depends_on ON card_dependencies(depends_on_card_id)",
        )
        .execute(&self.pool)
        .await?;
        Ok(())
    }

    pub async fn list_cards(&self) -> Result<Vec<Card>, KanbanError> {
        let rows = sqlx::query(
            "SELECT id, title, description, status, position, created_at, updated_at FROM cards ORDER BY CASE status WHEN 'todo' THEN 0 WHEN 'doing' THEN 1 ELSE 2 END, position, created_at",
        )
        .fetch_all(&self.pool)
        .await?;

        let mut cards = Vec::with_capacity(rows.len());
        for row in rows {
            let mut card = card_from_row(row)?;
            card.depends_on_ids = self.list_dependency_ids(&card.id).await?;
            card.blocked_by_ids = self.list_blocked_by_ids(&card.id).await?;
            cards.push(card);
        }
        Ok(cards)
    }

    pub async fn create_card(&self, input: CreateCard) -> Result<Card, KanbanError> {
        let title = clean_title(input.title)?;
        let status = input.status.unwrap_or(CardStatus::Todo);
        let mut tx = self.pool.begin().await?;
        let position = next_position(&mut tx, status).await?;
        let id = Uuid::new_v4().to_string();
        let now = Utc::now().to_rfc3339();

        sqlx::query(
            "INSERT INTO cards (id, title, description, status, position, created_at, updated_at) VALUES (?, ?, ?, ?, ?, ?, ?)",
        )
        .bind(&id)
        .bind(&title)
        .bind(input.description)
        .bind(status.as_str())
        .bind(position)
        .bind(&now)
        .bind(&now)
        .execute(&mut *tx)
        .await?;
        tx.commit().await?;

        self.get_card(&id).await
    }

    pub async fn set_card_dependencies(
        &self,
        id: String,
        depends_on_ids: Vec<String>,
    ) -> Result<Card, KanbanError> {
        self.get_card(&id).await?;
        let depends_on_ids = normalize_dependency_ids(depends_on_ids);

        for depends_on_id in &depends_on_ids {
            if depends_on_id == &id {
                return Err(KanbanError::SelfDependency);
            }
            self.get_card(depends_on_id).await?;
            if self.dependency_reaches(depends_on_id, &id).await? {
                return Err(KanbanError::DependencyCycle);
            }
        }

        let now = Utc::now().to_rfc3339();
        let mut tx = self.pool.begin().await?;
        sqlx::query("DELETE FROM card_dependencies WHERE card_id = ?")
            .bind(&id)
            .execute(&mut *tx)
            .await?;

        for depends_on_id in depends_on_ids {
            sqlx::query(
                "INSERT INTO card_dependencies (card_id, depends_on_card_id) VALUES (?, ?)",
            )
            .bind(&id)
            .bind(depends_on_id)
            .execute(&mut *tx)
            .await?;
        }

        sqlx::query("UPDATE cards SET updated_at = ? WHERE id = ?")
            .bind(&now)
            .bind(&id)
            .execute(&mut *tx)
            .await?;
        tx.commit().await?;

        self.get_card(&id).await
    }

    pub async fn update_card(&self, id: String, input: UpdateCard) -> Result<Card, KanbanError> {
        let mut card = self.get_card(&id).await?;
        if let Some(title) = input.title {
            card.title = clean_title(title)?;
        }
        if input.description.is_some() {
            card.description = input.description;
        }
        let new_status = input.status.unwrap_or(card.status);
        let now = Utc::now().to_rfc3339();

        let mut tx = self.pool.begin().await?;
        if new_status != card.status {
            let position = next_position(&mut tx, new_status).await?;
            sqlx::query("UPDATE cards SET title = ?, description = ?, status = ?, position = ?, updated_at = ? WHERE id = ?")
                .bind(&card.title)
                .bind(&card.description)
                .bind(new_status.as_str())
                .bind(position)
                .bind(&now)
                .bind(&id)
                .execute(&mut *tx)
                .await?;
            normalize_status(&mut tx, card.status).await?;
            normalize_status(&mut tx, new_status).await?;
        } else {
            sqlx::query("UPDATE cards SET title = ?, description = ?, updated_at = ? WHERE id = ?")
                .bind(&card.title)
                .bind(&card.description)
                .bind(&now)
                .bind(&id)
                .execute(&mut *tx)
                .await?;
        }
        tx.commit().await?;

        self.get_card(&id).await
    }

    pub async fn delete_card(&self, id: String) -> Result<(), KanbanError> {
        let card = self.get_card(&id).await?;
        let mut tx = self.pool.begin().await?;
        sqlx::query("DELETE FROM card_dependencies WHERE card_id = ? OR depends_on_card_id = ?")
            .bind(&id)
            .bind(&id)
            .execute(&mut *tx)
            .await?;
        let result = sqlx::query("DELETE FROM cards WHERE id = ?")
            .bind(&id)
            .execute(&mut *tx)
            .await?;
        if result.rows_affected() == 0 {
            return Err(KanbanError::CardNotFound(id));
        }
        normalize_status(&mut tx, card.status).await?;
        tx.commit().await?;
        Ok(())
    }

    pub async fn move_card(
        &self,
        id: String,
        status: CardStatus,
        position: i64,
    ) -> Result<Card, KanbanError> {
        let card = self.get_card(&id).await?;
        let target_position = position.max(0);
        let now = Utc::now().to_rfc3339();
        let mut tx = self.pool.begin().await?;

        sqlx::query("UPDATE cards SET status = ?, position = ?, updated_at = ? WHERE id = ?")
            .bind(status.as_str())
            .bind(target_position)
            .bind(&now)
            .bind(&id)
            .execute(&mut *tx)
            .await?;

        normalize_status(&mut tx, card.status).await?;
        normalize_status(&mut tx, status).await?;
        tx.commit().await?;

        self.get_card(&id).await
    }

    async fn get_card(&self, id: &str) -> Result<Card, KanbanError> {
        let row = sqlx::query(
            "SELECT id, title, description, status, position, created_at, updated_at FROM cards WHERE id = ?",
        )
        .bind(id)
        .fetch_optional(&self.pool)
        .await?;

        let mut card = row
            .map(card_from_row)
            .transpose()?
            .ok_or_else(|| KanbanError::CardNotFound(id.to_string()))?;
        card.depends_on_ids = self.list_dependency_ids(id).await?;
        card.blocked_by_ids = self.list_blocked_by_ids(id).await?;
        Ok(card)
    }

    async fn list_dependency_ids(&self, id: &str) -> Result<Vec<String>, KanbanError> {
        let rows = sqlx::query(
            r#"
            SELECT depends_on_card_id
            FROM card_dependencies
            WHERE card_id = ?
            ORDER BY depends_on_card_id
            "#,
        )
        .bind(id)
        .fetch_all(&self.pool)
        .await?;

        rows.into_iter()
            .map(|row| row.try_get("depends_on_card_id").map_err(KanbanError::from))
            .collect()
    }

    async fn list_blocked_by_ids(&self, id: &str) -> Result<Vec<String>, KanbanError> {
        let rows = sqlx::query(
            r#"
            SELECT card_id
            FROM card_dependencies
            WHERE depends_on_card_id = ?
            ORDER BY card_id
            "#,
        )
        .bind(id)
        .fetch_all(&self.pool)
        .await?;

        rows.into_iter()
            .map(|row| row.try_get("card_id").map_err(KanbanError::from))
            .collect()
    }

    async fn dependency_reaches(
        &self,
        start_id: &str,
        target_id: &str,
    ) -> Result<bool, KanbanError> {
        let mut visited = HashSet::new();
        let mut stack = vec![start_id.to_string()];

        while let Some(id) = stack.pop() {
            if !visited.insert(id.clone()) {
                continue;
            }
            if id == target_id {
                return Ok(true);
            }
            let dependencies = self.list_dependency_ids(&id).await?;
            stack.extend(dependencies);
        }

        Ok(false)
    }
}

pub fn default_db_path() -> PathBuf {
    dirs::data_dir()
        .unwrap_or_else(|| std::env::current_dir().unwrap_or_else(|_| PathBuf::from(".")))
        .join("com.funwarioisii.mitorero")
        .join("mitorero.sqlite3")
}

fn clean_title(title: String) -> Result<String, KanbanError> {
    let trimmed = title.trim().to_string();
    if trimmed.is_empty() {
        Err(KanbanError::EmptyTitle)
    } else {
        Ok(trimmed)
    }
}

fn card_from_row(row: sqlx::sqlite::SqliteRow) -> Result<Card, KanbanError> {
    let status: String = row.try_get("status")?;
    Ok(Card {
        id: row.try_get("id")?,
        title: row.try_get("title")?,
        description: row.try_get("description")?,
        status: CardStatus::from_str(&status)?,
        position: row.try_get("position")?,
        depends_on_ids: Vec::new(),
        blocked_by_ids: Vec::new(),
        created_at: row.try_get("created_at")?,
        updated_at: row.try_get("updated_at")?,
    })
}

fn normalize_dependency_ids(ids: Vec<String>) -> Vec<String> {
    let mut seen = HashSet::new();
    ids.into_iter()
        .map(|id| id.trim().to_string())
        .filter(|id| !id.is_empty())
        .filter(|id| seen.insert(id.clone()))
        .collect()
}

async fn next_position(
    tx: &mut Transaction<'_, sqlx::Sqlite>,
    status: CardStatus,
) -> Result<i64, KanbanError> {
    let row = sqlx::query(
        "SELECT COALESCE(MAX(position), -1) + 1 AS next_position FROM cards WHERE status = ?",
    )
    .bind(status.as_str())
    .fetch_one(&mut **tx)
    .await?;
    Ok(row.try_get("next_position")?)
}

async fn normalize_status(
    tx: &mut Transaction<'_, sqlx::Sqlite>,
    status: CardStatus,
) -> Result<(), KanbanError> {
    let rows = sqlx::query(
        "SELECT id FROM cards WHERE status = ? ORDER BY position, updated_at, created_at",
    )
    .bind(status.as_str())
    .fetch_all(&mut **tx)
    .await?;

    for (position, row) in rows.into_iter().enumerate() {
        let id: String = row.try_get("id")?;
        sqlx::query("UPDATE cards SET position = ? WHERE id = ?")
            .bind(position as i64)
            .bind(id)
            .execute(&mut **tx)
            .await?;
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[tokio::test]
    async fn creates_cards_with_positions() {
        let db = KanbanDb::connect_in_memory().await.unwrap();
        let first = db
            .create_card(CreateCard {
                title: "First".into(),
                description: None,
                status: None,
            })
            .await
            .unwrap();
        let second = db
            .create_card(CreateCard {
                title: "Second".into(),
                description: Some("notes".into()),
                status: Some(CardStatus::Todo),
            })
            .await
            .unwrap();

        assert_eq!(first.position, 0);
        assert_eq!(second.position, 1);
        assert_eq!(second.description.as_deref(), Some("notes"));
    }

    #[tokio::test]
    async fn validates_empty_title() {
        let db = KanbanDb::connect_in_memory().await.unwrap();
        let result = db
            .create_card(CreateCard {
                title: " ".into(),
                description: None,
                status: None,
            })
            .await;

        assert!(matches!(result, Err(KanbanError::EmptyTitle)));
    }

    #[tokio::test]
    async fn normalizes_positions_after_move_and_delete() {
        let db = KanbanDb::connect_in_memory().await.unwrap();
        let first = db
            .create_card(CreateCard {
                title: "First".into(),
                description: None,
                status: None,
            })
            .await
            .unwrap();
        let second = db
            .create_card(CreateCard {
                title: "Second".into(),
                description: None,
                status: None,
            })
            .await
            .unwrap();

        db.move_card(second.id.clone(), CardStatus::Doing, 0)
            .await
            .unwrap();
        db.delete_card(first.id).await.unwrap();
        let cards = db.list_cards().await.unwrap();

        assert_eq!(cards.len(), 1);
        assert_eq!(cards[0].id, second.id);
        assert_eq!(cards[0].status, CardStatus::Doing);
        assert_eq!(cards[0].position, 0);
    }

    #[tokio::test]
    async fn stores_card_dependencies() {
        let db = KanbanDb::connect_in_memory().await.unwrap();
        let blocker = db
            .create_card(CreateCard {
                title: "Blocker".into(),
                description: None,
                status: None,
            })
            .await
            .unwrap();
        let blocked = db
            .create_card(CreateCard {
                title: "Blocked".into(),
                description: None,
                status: None,
            })
            .await
            .unwrap();

        let updated = db
            .set_card_dependencies(
                blocked.id.clone(),
                vec![blocker.id.clone(), blocker.id.clone()],
            )
            .await
            .unwrap();

        assert_eq!(updated.depends_on_ids, vec![blocker.id.clone()]);
        assert_eq!(
            db.get_card(&blocker.id).await.unwrap().blocked_by_ids,
            vec![blocked.id]
        );
    }

    #[tokio::test]
    async fn rejects_dependency_cycles() {
        let db = KanbanDb::connect_in_memory().await.unwrap();
        let first = db
            .create_card(CreateCard {
                title: "First".into(),
                description: None,
                status: None,
            })
            .await
            .unwrap();
        let second = db
            .create_card(CreateCard {
                title: "Second".into(),
                description: None,
                status: None,
            })
            .await
            .unwrap();

        db.set_card_dependencies(first.id.clone(), vec![second.id.clone()])
            .await
            .unwrap();
        let result = db
            .set_card_dependencies(second.id.clone(), vec![first.id.clone()])
            .await;

        assert!(matches!(result, Err(KanbanError::DependencyCycle)));
    }
}
