mod keychain;
mod vault;
// The engine itself (main-device mode), on desktop and Android.
#[cfg(not(target_os = "ios"))]
mod engine_host;

#[cfg(not(target_os = "ios"))]
use tauri::Manager;

#[cfg_attr(mobile, tauri::mobile_entry_point)]
pub fn run() {
    #[allow(unused_mut)]
    let mut builder = tauri::Builder::default()
        .plugin(tauri_plugin_opener::init())
        .plugin(tauri_plugin_dialog::init())
        .plugin(tauri_plugin_notification::init());

    #[cfg(not(target_os = "ios"))]
    {
        builder = builder.setup(|app| {
            match engine_host::EngineHost::new(app) {
                Ok(host) => {
                    // Start the engine before the window loads, so the reader
                    // finds it on its first request.
                    host.boot();
                    app.manage(host);
                }
                Err(e) => eprintln!("can't set up the engine: {e}"),
            }
            Ok(())
        });
    }

    builder
        .invoke_handler(tauri::generate_handler![
            keychain::keychain_set,
            keychain::keychain_get,
            keychain::keychain_delete,
            vault::scan_vault,
            #[cfg(not(target_os = "ios"))]
            engine_host::device_info,
            #[cfg(not(target_os = "ios"))]
            engine_host::become_main_device,
            #[cfg(not(target_os = "ios"))]
            engine_host::become_reader,
            #[cfg(not(target_os = "ios"))]
            engine_host::set_sharing,
            #[cfg(not(target_os = "ios"))]
            engine_host::new_access_key,
        ])
        .build(tauri::generate_context!())
        .expect("error while building tauri application")
        .run(|_app, _event| {
            #[cfg(not(target_os = "ios"))]
            if let tauri::RunEvent::Exit = _event {
                if let Some(host) = _app.try_state::<engine_host::EngineHost>() {
                    host.shutdown();
                }
            }
        });
}
