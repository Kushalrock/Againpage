//! "Main device" mode: the Againpage engine running inside the desktop app.
//!
//! At setup the user picks one of two roles for this device:
//! - **main**: notes live here; the engine indexes them, writes editions and
//!   serves the reader (and, if sharing is on, other devices on the network);
//! - **reader**: the app only reads from another device or a server.
//!
//! The choice, port and access key are kept in `device.json` in the app's
//! config folder. The engine's database lives in `<app data>/engine/`.
//!
//! The engine always requires the access key, even when it only listens on
//! this computer: any web page open in a browser could otherwise talk to a
//! port on localhost and read your notes.

use std::net::{IpAddr, Ipv4Addr, SocketAddr};
use std::path::PathBuf;
use std::sync::Mutex;

use againpage_engine::{Config, Running};
use serde::{Deserialize, Serialize};
use tauri::Manager;

/// The port a main device prefers, so other devices keep the same address.
const DEFAULT_PORT: u16 = 47800;

#[derive(Clone, Debug, Default, Serialize, Deserialize)]
struct DeviceConfig {
    /// "main" | "reader"; None until the user has chosen.
    mode: Option<String>,
    port: Option<u16>,
    /// Listen on the network (not only this computer) so other devices can read.
    share: bool,
    key: Option<String>,
}

pub struct EngineHost {
    config_path: PathBuf,
    data_dir: PathBuf,
    config: Mutex<DeviceConfig>,
    running: Mutex<Option<Running>>,
    last_error: Mutex<Option<String>>,
}

/// What the reader needs to know about this device.
#[derive(Serialize)]
pub struct DeviceInfo {
    mode: Option<String>,
    /// Where this app's own reader reaches the local engine (main mode only).
    api: Option<String>,
    key: Option<String>,
    share: bool,
    /// Addresses other devices can use (when sharing).
    addresses: Vec<String>,
    error: Option<String>,
    /// This app's own program file, which assistants like Claude Desktop
    /// start as an MCP bridge (`<exe> mcp --url … --key …`).
    exe: Option<String>,
}

fn new_key() -> String {
    use rand::RngCore;
    let mut b = [0u8; 24];
    rand::rng().fill_bytes(&mut b);
    b.iter().map(|x| format!("{x:02x}")).collect()
}

/// This computer's address on the local network. Connecting a UDP socket sends
/// nothing; it only asks the OS which interface it would route through.
fn lan_ip() -> Option<IpAddr> {
    let s = std::net::UdpSocket::bind("0.0.0.0:0").ok()?;
    s.connect("192.0.2.1:80").ok()?;
    let ip = s.local_addr().ok()?.ip();
    (!ip.is_loopback() && !ip.is_unspecified()).then_some(ip)
}

impl EngineHost {
    pub fn new(app: &tauri::App) -> Result<Self, String> {
        let config_dir = app.path().app_config_dir().map_err(|e| e.to_string())?;
        let data_dir = app.path().app_data_dir().map_err(|e| e.to_string())?.join("engine");
        std::fs::create_dir_all(&config_dir).map_err(|e| e.to_string())?;
        let config_path = config_dir.join("device.json");
        let config = std::fs::read(&config_path)
            .ok()
            .and_then(|b| serde_json::from_slice::<DeviceConfig>(&b).ok())
            .unwrap_or_default();
        Ok(EngineHost {
            config_path,
            data_dir,
            config: Mutex::new(config),
            running: Mutex::new(None),
            last_error: Mutex::new(None),
        })
    }

    fn save(&self, c: &DeviceConfig) -> Result<(), String> {
        let tmp = self.config_path.with_extension("json.tmp");
        std::fs::write(&tmp, serde_json::to_vec_pretty(c).map_err(|e| e.to_string())?).map_err(|e| e.to_string())?;
        std::fs::rename(&tmp, &self.config_path).map_err(|e| e.to_string())
    }

    pub fn info(&self) -> DeviceInfo {
        let c = self.config.lock().unwrap().clone();
        let running = self.running.lock().unwrap();
        let port = running.as_ref().map(|r| r.addr.port());
        let main = c.mode.as_deref() == Some("main");
        let addresses = match (main && c.share, port) {
            (true, Some(p)) => lan_ip().map(|ip| vec![format!("http://{ip}:{p}")]).unwrap_or_default(),
            _ => vec![],
        };
        DeviceInfo {
            mode: c.mode.clone(),
            api: port.filter(|_| main).map(|p| format!("http://127.0.0.1:{p}")),
            key: if main { c.key.clone() } else { None },
            share: c.share,
            addresses,
            error: self.last_error.lock().unwrap().clone(),
            exe: std::env::current_exe().ok().map(|p| p.display().to_string()),
        }
    }

    fn stop(&self) {
        if let Some(r) = self.running.lock().unwrap().take() {
            r.stop();
        }
    }

    /// (Re)start the engine with the current config. Tries the saved port first
    /// (a just-stopped engine may need a moment to let go of it), then any port.
    async fn start(&self) -> Result<(), String> {
        self.stop();
        let mut c = self.config.lock().unwrap().clone();
        if c.key.is_none() {
            c.key = Some(new_key());
        }
        let host = if c.share { IpAddr::V4(Ipv4Addr::UNSPECIFIED) } else { IpAddr::V4(Ipv4Addr::LOCALHOST) };
        let preferred = c.port.unwrap_or(DEFAULT_PORT);
        let mut result = Err("not started".to_string());
        for (attempt, port) in [preferred, preferred, preferred, 0].into_iter().enumerate() {
            if attempt > 0 && port != 0 {
                tokio::time::sleep(std::time::Duration::from_millis(200)).await;
            }
            let cfg = Config { data_dir: self.data_dir.clone(), bind: SocketAddr::new(host, port), token: c.key.clone() };
            result = againpage_engine::start(cfg).await.map_err(|e| format!("{e:#}"));
            if result.is_ok() {
                break;
            }
        }
        match result {
            Ok(running) => {
                c.port = Some(running.addr.port());
                *self.running.lock().unwrap() = Some(running);
                *self.last_error.lock().unwrap() = None;
                *self.config.lock().unwrap() = c.clone();
                self.save(&c)
            }
            Err(e) => {
                *self.last_error.lock().unwrap() = Some(e.clone());
                Err(e)
            }
        }
    }

    /// Called once at app start: bring the engine up if this is the main device.
    pub fn boot(&self) {
        if self.config.lock().unwrap().mode.as_deref() == Some("main") {
            if let Err(e) = tauri::async_runtime::block_on(self.start()) {
                eprintln!("engine failed to start: {e}");
            }
        }
    }

    pub fn shutdown(&self) {
        self.stop();
    }

    fn update(&self, f: impl FnOnce(&mut DeviceConfig)) -> Result<(), String> {
        let mut c = self.config.lock().unwrap();
        f(&mut c);
        let snapshot = c.clone();
        drop(c);
        self.save(&snapshot)
    }
}

#[tauri::command]
pub fn device_info(host: tauri::State<'_, EngineHost>) -> DeviceInfo {
    host.info()
}

/// Make this the main device: start the engine here.
#[tauri::command]
pub async fn become_main_device(host: tauri::State<'_, EngineHost>) -> Result<DeviceInfo, String> {
    host.update(|c| c.mode = Some("main".into()))?;
    host.start().await?;
    Ok(host.info())
}

/// Read from another device instead. The local engine stops; its data is kept,
/// so switching back picks up where it left off.
#[tauri::command]
pub fn become_reader(host: tauri::State<'_, EngineHost>) -> Result<DeviceInfo, String> {
    host.stop();
    host.update(|c| c.mode = Some("reader".into()))?;
    Ok(host.info())
}

/// Let other devices on the network connect (or stop letting them).
#[tauri::command]
pub async fn set_sharing(host: tauri::State<'_, EngineHost>, share: bool) -> Result<DeviceInfo, String> {
    host.update(|c| c.share = share)?;
    host.start().await?;
    Ok(host.info())
}

/// Replace the access key: every paired device has to be paired again.
#[tauri::command]
pub async fn new_access_key(host: tauri::State<'_, EngineHost>) -> Result<DeviceInfo, String> {
    host.update(|c| c.key = Some(new_key()))?;
    host.start().await?;
    Ok(host.info())
}
