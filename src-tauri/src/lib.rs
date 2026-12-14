mod auth;
mod content;
mod game;
mod instances;
mod util;

#[cfg_attr(mobile, tauri::mobile_entry_point)]
pub fn run() {
    tauri::Builder::default()
        .plugin(tauri_plugin_dialog::init())
        .plugin(tauri_plugin_opener::init())
        .invoke_handler(tauri::generate_handler![
            auth::start_ms_login,
            auth::complete_ms_login,
            auth::get_saved_accounts,
            auth::remove_account,
            game::get_versions,
            game::launch_instance,
            instances::list_instances,
            instances::create_instance,
            instances::update_instance,
            instances::delete_instance,
            instances::open_instance_dir,
            instances::get_loader_versions,
            content::search_content,
            content::install_content,
            content::list_content,
            content::remove_content
        ])
        .run(tauri::generate_context!())
        .expect("error while running tauri application");
}
