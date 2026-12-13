//! phone-boost: honest performance + battery tool for Termux (no root).
//!
//! What it CAN do without root:
//! - status: battery level/temp/health, RAM, storage pressure, load, uptime
//! - hogs:   top memory processes visible to Termux + biggest app cache dirs
//! - clean:  delete app cache folders under /sdcard/Android/data/*/cache
//! - watch:  sample battery % over time, report drain rate (%/hour)
//! - tips:   concrete settings that actually save battery on OxygenOS
//!
//! What it CANNOT do (needs root, and RAM-booster apps that claim it are lying):
//! kill other apps, change CPU governor, force-stop background services.

use std::collections::HashMap;
use std::fs;
use std::path::{Path, PathBuf};
use std::time::{Duration, Instant};

fn read_trim(p: &str) -> Option<String> {
    fs::read_to_string(p).ok().map(|s| s.trim().to_string())
}

fn human(bytes: u64) -> String {
    const U: [&str; 5] = ["B", "KB", "MB", "GB", "TB"];
    let mut v = bytes as f64;
    let mut i = 0;
    while v >= 1024.0 && i < 4 {
        v /= 1024.0;
        i += 1;
    }
    if i == 0 {
        format!("{} {}", bytes, U[i])
    } else {
        format!("{:.1} {}", v, U[i])
    }
}

// ---------- battery ----------
struct Battery {
    level: Option<i64>,
    temp_c: Option<f64>,
    status: Option<String>,
    health: Option<String>,
    voltage_mv: Option<i64>,
}

fn battery() -> Battery {
    // Termux:API first (termux-battery-status JSON), else sysfs.
    if let Ok(out) = std::process::Command::new("termux-battery-status").output() {
        let text = String::from_utf8_lossy(&out.stdout);
        let num = |key: &str| -> Option<f64> {
            let pat = format!("\"{}\"", key);
            let i = text.find(&pat)? + pat.len();
            let rest = text[i..].trim_start_matches([':', ' ', '\n']);
            let end = rest.find(|c: char| !(c.is_ascii_digit() || c == '.' || c == '-'))?;
            rest[..end].parse().ok()
        };
        let string = |key: &str| -> Option<String> {
            let pat = format!("\"{}\"", key);
            let i = text.find(&pat)? + pat.len();
            let rest = text[i..].trim_start_matches([':', ' ', '\n', '"']);
            let end = rest.find('"')?;
            Some(rest[..end].to_string())
        };
        if let Some(level) = num("percentage") {
            return Battery {
                level: Some(level as i64),
                temp_c: num("temperature"),
                status: string("status"),
                health: string("health"),
                voltage_mv: None,
            };
        }
    }
    let base = "/sys/class/power_supply/battery";
    let level = read_trim(&format!("{base}/capacity")).and_then(|s| s.parse().ok());
    let temp_c = read_trim(&format!("{base}/temp"))
        .and_then(|s| s.parse::<f64>().ok())
        .map(|t| if t > 100.0 { t / 10.0 } else { t });
    Battery {
        level,
        temp_c,
        status: read_trim(&format!("{base}/status")),
        health: read_trim(&format!("{base}/health")),
        voltage_mv: read_trim(&format!("{base}/voltage_now"))
            .and_then(|s| s.parse::<i64>().ok())
            .map(|v| if v > 100_000 { v / 1000 } else { v }),
    }
}

// ---------- memory / load ----------
fn meminfo() -> HashMap<String, u64> {
    let mut m = HashMap::new();
    if let Ok(s) = fs::read_to_string("/proc/meminfo") {
        for line in s.lines() {
            let mut it = line.split_whitespace();
            if let (Some(k), Some(v)) = (it.next(), it.next()) {
                if let Ok(n) = v.parse::<u64>() {
                    m.insert(k.trim_end_matches(':').to_string(), n * 1024);
                }
            }
        }
    }
    m
}

fn loadavg() -> String {
    read_trim("/proc/loadavg")
        .map(|s| s.split_whitespace().take(3).collect::<Vec<_>>().join(" "))
        .unwrap_or_else(|| "?".into())
}

fn uptime() -> String {
    let secs = read_trim("/proc/uptime")
        .and_then(|s| s.split_whitespace().next().map(|x| x.to_string()))
        .and_then(|s| s.parse::<f64>().ok())
        .unwrap_or(0.0) as u64;
    format!("{}d {}h {}m", secs / 86400, (secs % 86400) / 3600, (secs % 3600) / 60)
}

fn storage() -> Option<(u64, u64)> {
    // statvfs via df is simplest and portable in Termux.
    let out = std::process::Command::new("df").arg("-k").arg("/sdcard").output().ok()?;
    let text = String::from_utf8_lossy(&out.stdout);
    let line = text.lines().nth(1)?;
    let cols: Vec<&str> = line.split_whitespace().collect();
    if cols.len() >= 4 {
        let total: u64 = cols[1].parse().ok()?;
        let avail: u64 = cols[3].parse().ok()?;
        return Some((total * 1024, avail * 1024));
    }
    None
}

fn cmd_status() {
    let b = battery();
    println!("== BATTERY ==");
    match b.level {
        Some(l) => println!("Level:   {}%", l),
        None => println!("Level:   (not readable without Termux:API — pkg install termux-api + Termux:API app)"),
    }
    if let Some(t) = b.temp_c {
        let warn = if t >= 40.0 { "  <-- HOT, charging + gaming is cooking it" } else { "" };
        println!("Temp:    {:.1} C{}", t, warn);
    }
    if let Some(s) = b.status { println!("Status:  {}", s); }
    if let Some(h) = b.health { println!("Health:  {}", h); }
    if let Some(v) = b.voltage_mv { println!("Voltage: {} mV", v); }

    let m = meminfo();
    let total = *m.get("MemTotal").unwrap_or(&0);
    let avail = *m.get("MemAvailable").unwrap_or(&0);
    println!("\n== MEMORY ==");
    println!("RAM:     {} free of {} ({:.0}% free)", human(avail), human(total),
        if total > 0 { avail as f64 * 100.0 / total as f64 } else { 0.0 });
    if total > 0 && (avail as f64 / total as f64) < 0.15 {
        println!("         Low free RAM = apps reload + stutter. See `hogs`.");
    }
    println!("Load:    {}   Uptime: {}", loadavg(), uptime());

    println!("\n== STORAGE ==");
    match storage() {
        Some((t, a)) => {
            println!("/sdcard: {} free of {} ({:.0}% free)", human(a), human(t), a as f64 * 100.0 / t as f64);
            if a < 10 * 1024 * 1024 * 1024 {
                println!("         Under 10 GB free: Android slows down (TRIM/GC starved). Run phone-cleaner.");
            }
        }
        None => println!("(df /sdcard failed)"),
    }
}

// ---------- hogs ----------
fn dir_size(p: &Path, depth: u32) -> u64 {
    if depth == 0 { return 0; }
    let mut total = 0;
    if let Ok(rd) = fs::read_dir(p) {
        for e in rd.flatten() {
            let path = e.path();
            match e.file_type() {
                Ok(t) if t.is_dir() => total += dir_size(&path, depth - 1),
                Ok(t) if t.is_file() => total += e.metadata().map(|m| m.len()).unwrap_or(0),
                _ => {}
            }
        }
    }
    total
}

fn cache_dirs() -> Vec<(u64, PathBuf)> {
    let mut out = Vec::new();
    let base = Path::new("/sdcard/Android/data");
    if let Ok(rd) = fs::read_dir(base) {
        for e in rd.flatten() {
            let cache = e.path().join("cache");
            if cache.is_dir() {
                let s = dir_size(&cache, 6);
                if s > 0 { out.push((s, cache)); }
            }
        }
    }
    out.sort_by(|a, b| b.0.cmp(&a.0));
    out
}

fn cmd_hogs() {
    println!("== TOP MEMORY PROCESSES (visible to Termux) ==");
    let mut procs: Vec<(u64, String)> = Vec::new();
    if let Ok(rd) = fs::read_dir("/proc") {
        for e in rd.flatten() {
            let name = e.file_name().to_string_lossy().to_string();
            if !name.chars().all(|c| c.is_ascii_digit()) { continue; }
            let status = fs::read_to_string(e.path().join("status")).unwrap_or_default();
            let mut rss = 0u64;
            let mut pname = String::new();
            for line in status.lines() {
                if let Some(v) = line.strip_prefix("VmRSS:") {
                    rss = v.split_whitespace().next().and_then(|x| x.parse().ok()).unwrap_or(0) * 1024;
                }
                if let Some(v) = line.strip_prefix("Name:") {
                    pname = v.trim().to_string();
                }
            }
            if rss > 0 { procs.push((rss, format!("{} (pid {})", pname, name))); }
        }
    }
    procs.sort_by(|a, b| b.0.cmp(&a.0));
    for (rss, n) in procs.iter().take(10) {
        println!("{:>10}  {}", human(*rss), n);
    }
    println!("(Android hides other apps' processes without root — for app battery use:");
    println!(" Settings > Battery > Battery usage. That screen is the truth.)");

    println!("\n== BIGGEST APP CACHE DIRS ==");
    let caches = cache_dirs();
    if caches.is_empty() {
        println!("None readable.");
    }
    for (s, p) in caches.iter().take(15) {
        println!("{:>10}  {}", human(*s), p.display());
    }
    let total: u64 = caches.iter().map(|c| c.0).sum();
    println!("Total cache: {}  ->  `phone-boost clean --apply` deletes it", human(total));
}

// ---------- clean ----------
fn cmd_clean(apply: bool) {
    let caches = cache_dirs();
    let total: u64 = caches.iter().map(|c| c.0).sum();
    if !apply {
        println!("Dry run: {} of app cache in {} dirs.", human(total), caches.len());
        println!("Re-run with --apply to delete. Apps rebuild cache; no logins/data lost.");
        return;
    }
    let mut freed = 0u64;
    for (s, p) in &caches {
        // Delete contents, keep the cache dir itself.
        let mut ok = true;
        if let Ok(rd) = fs::read_dir(p) {
            for e in rd.flatten() {
                let path = e.path();
                let r = if path.is_dir() { fs::remove_dir_all(&path) } else { fs::remove_file(&path) };
                if r.is_err() { ok = false; }
            }
        }
        if ok { freed += s; }
        println!("{} {}", if ok { "cleared" } else { "partial" }, p.display());
    }
    println!("Freed ~{}", human(freed));
}

// ---------- watch ----------
fn cmd_watch(minutes: u64) {
    let start = battery().level;
    match start {
        None => {
            println!("Battery level not readable. Install Termux:API app + `pkg install termux-api`,");
            println!("or check Settings > Battery. Nothing to watch without a level reading.");
            return;
        }
        Some(l) => println!("Watching drain from {}% for {} min. Leave phone as-is...", l, minutes),
    }
    let t0 = Instant::now();
    std::thread::sleep(Duration::from_secs(minutes * 60));
    let end = battery().level.unwrap_or(0);
    let hours = t0.elapsed().as_secs_f64() / 3600.0;
    let dropped = (start.unwrap() - end) as f64;
    println!("{}% -> {}% in {:.2} h = {:.1}%/hour", start.unwrap(), end, hours, dropped / hours);
    println!("Screen-on normal: 8-15%/h. Idle overnight should be <1%/h; above that = wakelock hog.");
}

// ---------- tips ----------
fn cmd_tips() {
    println!("Settings that actually move battery/performance on OnePlus/OxygenOS:");
    println!("1. Settings > Battery > Battery usage: find the top drainer, restrict it");
    println!("   (App info > Battery > Restrict background). One bad app = most drain.");
    println!("2. Display: refresh rate 120Hz max (165Hz costs battery, barely visible),");
    println!("   dark mode on OLED, auto-brightness on.");
    println!("3. 5G: Settings > Mobile network > Preferred network 4G when signal is weak;");
    println!("   weak 5G hunting is a silent killer.");
    println!("4. Location: set apps to 'Only while in use'; turn off Wi-Fi/Bluetooth scanning.");
    println!("5. Keep 15-20 GB storage free; full storage = slow phone (see `status`).");
    println!("6. Charge 20-85% most days (Battery health > Charging limit) to slow wear;");
    println!("   heat is the real enemy: no gaming while fast-charging.");
    println!("7. Restart once a week. Boring, works.");
    println!("RAM-booster/task-killer apps make it WORSE: Android refills RAM by design,");
    println!("and killing apps forces expensive cold restarts. This tool won't pretend otherwise.");
}

fn main() {
    let args: Vec<String> = std::env::args().collect();
    match args.get(1).map(|s| s.as_str()) {
        Some("status") | None => cmd_status(),
        Some("hogs") => cmd_hogs(),
        Some("clean") => cmd_clean(args.iter().any(|a| a == "--apply")),
        Some("watch") => {
            let mins = args.get(2).and_then(|s| s.parse().ok()).unwrap_or(10);
            cmd_watch(mins);
        }
        Some("tips") => cmd_tips(),
        Some(other) => {
            eprintln!("unknown command: {other}");
            eprintln!("usage: phone-boost [status|hogs|clean [--apply]|watch <minutes>|tips]");
            std::process::exit(2);
        }
    }
}
