//! Bộ tự kiểm thử API headless (`--api-check` / `--api-watch [n]`) và
//! chế độ smoke self-test cho bản GPUI (`--self-test` / `ZAGI_SELF_TEST=1`).

use std::time::Duration;

use crate::api;

pub fn is_cli_self_test() -> bool {
    std::env::var("ZAGI_SELF_TEST")
        .map(|v| matches!(v.trim(), "1" | "true" | "yes"))
        .unwrap_or(false)
        || std::env::args().any(|a| a == "--self-test")
}

pub fn is_headless_self_test() -> bool {
    is_cli_self_test()
        && (std::env::var("ZAGI_HEADLESS")
            .map(|v| matches!(v.trim(), "1" | "true" | "yes"))
            .unwrap_or(false)
            || std::env::args().any(|a| a == "--headless"))
}

/// Phát hiện chế độ kiểm tra API headless:
/// - `Some(0)` = chạy 1 lần (`--api-check` / `ZAGI_API_CHECK=1`)
/// - `Some(n)` = chạy lặp liên tục mỗi `n` giây (`--api-watch [n]` / `ZAGI_API_WATCH=n`)
pub fn cli_api_check_mode() -> Option<u64> {
    if let Ok(v) = std::env::var("ZAGI_API_WATCH") {
        let secs = v.trim().parse::<u64>().unwrap_or(60).max(5);
        return Some(secs);
    }
    if std::env::var("ZAGI_API_CHECK")
        .map(|v| matches!(v.trim(), "1" | "true" | "yes"))
        .unwrap_or(false)
    {
        return Some(0);
    }
    let args: Vec<String> = std::env::args().collect();
    for (i, a) in args.iter().enumerate() {
        if a == "--api-watch" {
            let secs = args
                .get(i + 1)
                .and_then(|s| s.parse::<u64>().ok())
                .unwrap_or(60)
                .max(5);
            return Some(secs);
        }
        if a == "--api-check" {
            return Some(0);
        }
    }
    None
}

/// Chạy kiểm tra toàn bộ API đọc (1 lần hoặc định kỳ liên tục) mà không cần mở cửa sổ GUI.
pub fn run_headless_api_check(watch_secs: u64) -> i32 {
    let rt = match tokio::runtime::Builder::new_multi_thread()
        .enable_all()
        .build()
    {
        Ok(r) => r,
        Err(e) => {
            eprintln!("[api-check] tokio init failed: {e}");
            return 1;
        }
    };
    rt.block_on(async move {
        let mut round = 0u64;
        loop {
            round += 1;
            let report = api::probe_all_apis().await;
            println!("=== Zagi Call Live API Health Check (round #{round}) ===");
            for c in report["checks"].as_array().into_iter().flatten() {
                let ok = c["ok"].as_bool() == Some(true);
                let tag = if ok { "OK  " } else { "FAIL" };
                println!(
                    "  [{tag}] {:26} {:>4}ms  {}",
                    c["name"].as_str().unwrap_or(""),
                    c["ms"].as_u64().unwrap_or(0),
                    c["detail"].as_str().unwrap_or(""),
                );
            }
            let ok = report["ok"].as_bool() == Some(true);
            println!(
                "SUMMARY: {}/{} passed (failed={})",
                report["passed"], report["total"], report["failed"]
            );
            println!("[API_CHECK_RESULT] {report}");
            if watch_secs == 0 {
                return if ok { 0 } else { 1 };
            }
            println!("--- chờ {watch_secs}s cho lượt kiểm tra tiếp theo (Ctrl+C để dừng) ---");
            tokio::time::sleep(Duration::from_secs(watch_secs)).await;
        }
    })
}
