use crate::db::{Card, CardStatus, CreateCard, KanbanDb, KanbanError, UpdateCard};
use tauri::State;

#[tauri::command]
pub async fn list_cards(db: State<'_, KanbanDb>) -> Result<Vec<Card>, KanbanError> {
    db.list_cards().await
}

#[tauri::command]
pub async fn create_card(
    db: State<'_, KanbanDb>,
    title: String,
    description: Option<String>,
    status: Option<CardStatus>,
) -> Result<Card, KanbanError> {
    db.create_card(CreateCard {
        title,
        description,
        status,
    })
    .await
}

#[tauri::command]
pub async fn update_card(
    db: State<'_, KanbanDb>,
    id: String,
    title: Option<String>,
    description: Option<String>,
    status: Option<CardStatus>,
) -> Result<Card, KanbanError> {
    db.update_card(
        id,
        UpdateCard {
            title,
            description,
            status,
        },
    )
    .await
}

#[tauri::command]
pub async fn delete_card(db: State<'_, KanbanDb>, id: String) -> Result<(), KanbanError> {
    db.delete_card(id).await
}

#[tauri::command]
pub async fn move_card(
    db: State<'_, KanbanDb>,
    id: String,
    status: CardStatus,
    position: i64,
) -> Result<Card, KanbanError> {
    db.move_card(id, status, position).await
}

#[tauri::command]
pub async fn set_card_dependencies(
    db: State<'_, KanbanDb>,
    id: String,
    depends_on_ids: Vec<String>,
) -> Result<Card, KanbanError> {
    db.set_card_dependencies(id, depends_on_ids).await
}
