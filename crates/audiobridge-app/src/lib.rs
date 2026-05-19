/// 服务器配置 (从前端传入)
#[derive(Debug, serde::Deserialize)]
pub struct ServerConfig {
    pub listen_addr: String,
    pub tcp_port: u16,
    pub udp_port_base: u16,
    pub virtual_mic: String,
}

/// 客户端配置 (从前端传入)
#[derive(Debug, serde::Deserialize)]
pub struct ClientConfig {
    pub server_addr: String,
    pub tcp_port: u16,
    pub mic_device: String,
}

/// 应用状态
pub struct AppState {
    pub server_running: std::sync::Mutex<bool>,
}

/// 启动服务器
#[tauri::command]
fn start_server(config: ServerConfig, state: tauri::State<'_, AppState>) -> Result<String, String> {
    let mut running = state.server_running.lock().unwrap();
    if *running {
        return Err("Server already running".to_string());
    }
    *running = true;
    // TODO: Phase 3 - 实际启动 ControlServer 和 AudioReturnPipeline
    tracing::info!(
        "Server starting: {}:{} (UDP base: {}, virtual mic: {})",
        config.listen_addr, config.tcp_port, config.udp_port_base, config.virtual_mic
    );
    Ok(format!("Server listening on {}:{}", config.listen_addr, config.tcp_port))
}

/// 停止服务器
#[tauri::command]
fn stop_server(state: tauri::State<'_, AppState>) -> Result<(), String> {
    let mut running = state.server_running.lock().unwrap();
    *running = false;
    // TODO: Phase 3 - 实际停止
    Ok(())
}

/// 启动客户端
#[tauri::command]
fn start_client(config: ClientConfig, _state: tauri::State<'_, AppState>) -> Result<String, String> {
    // TODO: Phase 3 - 实际启动 ControlClient 和 MicForwardPipeline
    tracing::info!(
        "Client connecting to {}:{} (mic: {})",
        config.server_addr, config.tcp_port, config.mic_device
    );
    Ok(format!("Connected to {}:{}", config.server_addr, config.tcp_port))
}

/// 停止客户端
#[tauri::command]
fn stop_client(_state: tauri::State<'_, AppState>) -> Result<(), String> {
    // TODO: Phase 3 - 实际断开
    Ok(())
}

/// 获取音频设备列表
#[tauri::command]
fn list_audio_devices() -> Result<serde_json::Value, String> {
    let inputs: Vec<serde_json::Value> = audiobridge_core::audio::list_input_devices()
        .iter()
        .map(|d| serde_json::json!({"name": d.name, "is_default": d.is_default}))
        .collect();
    let outputs: Vec<serde_json::Value> = audiobridge_core::audio::list_output_devices()
        .iter()
        .map(|d| serde_json::json!({"name": d.name, "is_default": d.is_default}))
        .collect();
    Ok(serde_json::json!({"inputs": inputs, "outputs": outputs}))
}

pub fn run() {
    tauri::Builder::default()
        .manage(AppState {
            server_running: std::sync::Mutex::new(false),
        })
        .invoke_handler(tauri::generate_handler![
            start_server,
            stop_server,
            start_client,
            stop_client,
            list_audio_devices,
        ])
        .run(tauri::generate_context!())
        .expect("error while running tauri application");
}
