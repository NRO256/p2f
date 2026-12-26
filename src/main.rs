#![cfg_attr(not(test), windows_subsystem = "windows")]

use std::path::PathBuf;

use p2f_lib::ui;

fn error_log_path() -> PathBuf {
    std::env::current_exe()
        .ok()
        .map(|mut p| {
            p.set_file_name("p2f_error.log");
            p
        })
        .unwrap_or_else(|| std::env::temp_dir().join("p2f_error.log"))
}

fn write_error_log(content: &str) {
    let primary = error_log_path();
    if std::fs::write(&primary, content).is_err() {
        let fallback = std::env::temp_dir().join("p2f_error.log");
        if fallback != primary {
            let _ = std::fs::write(fallback, content);
        }
    }
}

fn main() {
    std::panic::set_hook(Box::new(|info| {
        let msg = format!("予期しないエラーが発生しました:\n{info}");
        write_error_log(&msg);
        ui::helpers::show_error_dialog("P2F 異常終了", &msg);
    }));

    if let Err(err) = ui::run_app() {
        write_error_log(&format!("起動エラー: {err}\n"));
        ui::helpers::show_error_dialog("P2F 起動エラー", &err);
        std::process::exit(1);
    }
}
