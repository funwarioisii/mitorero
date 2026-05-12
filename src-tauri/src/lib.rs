pub mod db;
pub mod mcp;
pub mod tauri_commands;

use db::KanbanDb;
use tauri::Manager;

#[cfg_attr(mobile, tauri::mobile_entry_point)]
pub fn run() {
    tauri::Builder::default()
        .setup(|app| {
            let path = app.path().app_data_dir()?.join("mitorero.sqlite3");
            let db = tauri::async_runtime::block_on(KanbanDb::connect(path))?;
            mcp::spawn_http_server(db.clone());
            app.manage(db);
            Ok(())
        })
        .invoke_handler(tauri::generate_handler![
            tauri_commands::list_cards,
            tauri_commands::create_card,
            tauri_commands::update_card,
            tauri_commands::delete_card,
            tauri_commands::move_card,
            tauri_commands::set_card_dependencies,
        ])
        .run(tauri::generate_context!())
        .expect("failed to run Tauri application");
}
