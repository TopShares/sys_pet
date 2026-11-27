use std::env;
use std::fs;
use std::path::PathBuf;

const CONFIG_FILE: &str = "config.ini";

/// 保存监控宠物的运行时配置，并负责读写用户配置文件。
#[derive(Clone)]
pub struct Config {
    pub refresh_ms: u32,
    pub disk_io_ms: u32,
    pub disk_space_ms: u32,
    pub always_on_top: bool,
    pub autostart: bool,
    pub opacity: u8,
    pub size: i32,
    pub text_size: i32,
    pub cpu_alert_percent: u32,
    pub memory_alert_percent: u32,
    pub disk_alert_percent: u32,
    pub window_x: i32,
    pub window_y: i32,
    pub hotkey_modifiers: u32,
    pub hotkey_vk: u32,
}

impl Default for Config {
    /// 返回直接编译进 exe 的默认配置。
    fn default() -> Self {
        Self {
            refresh_ms: 1_000,
            disk_io_ms: 1_000,
            disk_space_ms: 10_000,
            always_on_top: true,
            autostart: false,
            opacity: 245,
            size: 144,
            text_size: 16,
            cpu_alert_percent: 80,
            memory_alert_percent: 80,
            disk_alert_percent: 90,
            window_x: 80,
            window_y: 80,
            hotkey_modifiers: 3,
            hotkey_vk: b'P' as u32,
        }
    }
}

impl Config {
    /// 从用户配置文件读取配置，文件缺失或字段异常时保留默认值。
    pub fn load() -> Self {
        let mut config = Self::default();
        let Some(path) = config_path() else {
            return config;
        };

        let Ok(contents) = fs::read_to_string(path) else {
            return config;
        };

        for line in contents.lines() {
            let line = line.trim();
            if line.is_empty() || line.starts_with('#') || line.starts_with(';') {
                continue;
            }

            let Some((key, value)) = line.split_once('=') else {
                continue;
            };
            let key = key.trim();
            let value = value.trim();

            match key {
                "refresh_ms" => assign_u32(value, &mut config.refresh_ms),
                "disk_io_ms" => assign_u32(value, &mut config.disk_io_ms),
                "disk_space_ms" => assign_u32(value, &mut config.disk_space_ms),
                "always_on_top" => assign_bool(value, &mut config.always_on_top),
                "autostart" => assign_bool(value, &mut config.autostart),
                "opacity" => assign_u8(value, &mut config.opacity),
                "size" => assign_i32(value, &mut config.size),
                "text_size" => assign_i32(value, &mut config.text_size),
                "cpu_alert_percent" => assign_u32(value, &mut config.cpu_alert_percent),
                "memory_alert_percent" => assign_u32(value, &mut config.memory_alert_percent),
                "disk_alert_percent" => assign_u32(value, &mut config.disk_alert_percent),
                "window_x" => assign_i32(value, &mut config.window_x),
                "window_y" => assign_i32(value, &mut config.window_y),
                "hotkey_modifiers" => assign_u32(value, &mut config.hotkey_modifiers),
                "hotkey_vk" => assign_u32(value, &mut config.hotkey_vk),
                _ => {}
            }
        }

        config
    }

    /// 将当前配置写入用户配置文件，写入失败时保留当前运行状态。
    pub fn save(&self) {
        let Some(path) = config_path() else {
            return;
        };

        let Some(directory) = path.parent() else {
            return;
        };
        if fs::create_dir_all(directory).is_err() {
            return;
        }

        let contents = format!(
            "refresh_ms={}\ndisk_io_ms={}\ndisk_space_ms={}\nalways_on_top={}\nautostart={}\nopacity={}\nsize={}\ntext_size={}\ncpu_alert_percent={}\nmemory_alert_percent={}\ndisk_alert_percent={}\nwindow_x={}\nwindow_y={}\nhotkey_modifiers={}\nhotkey_vk={}\n",
            self.refresh_ms,
            self.disk_io_ms,
            self.disk_space_ms,
            self.always_on_top,
            self.autostart,
            self.opacity,
            self.size,
            self.text_size,
            self.cpu_alert_percent,
            self.memory_alert_percent,
            self.disk_alert_percent,
            self.window_x,
            self.window_y,
            self.hotkey_modifiers,
            self.hotkey_vk,
        );

        let _ = fs::write(path, contents);
    }
}

/// 返回当前 exe 同级的配置文件路径。
fn config_path() -> Option<PathBuf> {
    env::current_exe()
        .ok()
        .and_then(|exe| exe.parent().map(|directory| directory.join(CONFIG_FILE)))
}

/// 解析无符号整数，解析失败时保留原值。
fn assign_u32(value: &str, target: &mut u32) {
    if let Ok(parsed) = value.parse() {
        *target = parsed;
    }
}

/// 解析八位无符号整数，解析失败时保留原值。
fn assign_u8(value: &str, target: &mut u8) {
    if let Ok(parsed) = value.parse() {
        *target = parsed;
    }
}

/// 解析有符号整数，解析失败时保留原值。
fn assign_i32(value: &str, target: &mut i32) {
    if let Ok(parsed) = value.parse() {
        *target = parsed;
    }
}

/// 解析布尔值，解析失败时保留原值。
fn assign_bool(value: &str, target: &mut bool) {
    if let Ok(parsed) = value.parse() {
        *target = parsed;
    }
}
