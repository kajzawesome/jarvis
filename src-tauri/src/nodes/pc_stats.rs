//! CPU / RAM / GPU / disks. sysinfo + NVML in-process (no more spawning
//! nvidia-smi every refresh); LibreHardwareMonitor's WMI sensors (CPU temp/
//! fan) are still a PowerShell query, cached for 20s.
use crate::util::{payload, powershell, round1};
use anyhow::Result;
use nvml_wrapper::{enum_wrappers::device::TemperatureSensor, Nvml};
use once_cell::sync::Lazy;
use parking_lot::Mutex;
use serde_json::{json, Value};
use std::time::{Duration, Instant};
use sysinfo::{Disks, System};

static SYS: Lazy<Mutex<System>> = Lazy::new(|| {
    let mut s = System::new();
    s.refresh_cpu_all();
    Mutex::new(s)
});
static NVML: Lazy<Option<Nvml>> = Lazy::new(|| Nvml::init().ok());
static LHM: Lazy<Mutex<(Option<Instant>, Option<Vec<Value>>)>> = Lazy::new(|| Mutex::new((None, None)));

fn gpu() -> Option<Value> {
    let nvml = NVML.as_ref()?;
    let d = nvml.device_by_index(0).ok()?;
    let mem = d.memory_info().ok();
    Some(json!({
        "model": d.name().unwrap_or_else(|_| "NVIDIA GPU".into()),
        "utilization_pct": d.utilization_rates().ok().map(|u| u.gpu),
        "vram_used_mb": mem.as_ref().map(|m| m.used / 1_048_576),
        "vram_total_mb": mem.as_ref().map(|m| m.total / 1_048_576),
        "temp_c": d.temperature(TemperatureSensor::Gpu).ok(),
        "power_draw_w": d.power_usage().ok().map(|mw| mw as f64 / 1000.0),
        "fan_pct": d.fan_speed(0).ok(),
    }))
}

async fn lhm_sensors() -> Option<Vec<Value>> {
    {
        let c = LHM.lock();
        if let Some(at) = c.0 {
            if at.elapsed() < Duration::from_secs(20) {
                return c.1.clone();
            }
        }
    }
    let script = "Get-CimInstance -Namespace root/LibreHardwareMonitor -ClassName Sensor -ErrorAction Stop | \
        Where-Object { $_.SensorType -in @('Temperature','Fan') } | Select-Object Name,SensorType,Value | ConvertTo-Json -Compress";
    let rows = match powershell(script, 4000).await {
        Ok(out) if !out.trim().is_empty() => match serde_json::from_str::<Value>(out.trim()) {
            Ok(Value::Array(a)) => Some(a),
            Ok(v) => Some(vec![v]),
            Err(_) => None,
        },
        _ => None,
    };
    *LHM.lock() = (Some(Instant::now()), rows.clone());
    rows
}

pub async fn collect() -> Value {
    let (cpu_pct, cpu_model, cores, ram_used, ram_total) = {
        let mut s = SYS.lock();
        s.refresh_cpu_usage();
        s.refresh_memory();
        let model = s.cpus().first().map(|c| c.brand().trim().to_string()).unwrap_or_default();
        (s.global_cpu_usage() as f64, model, System::physical_core_count(), s.used_memory() as f64, s.total_memory() as f64)
    };
    let disks: Vec<Value> = Disks::new_with_refreshed_list()
        .iter()
        .filter(|d| d.total_space() > 0)
        .map(|d| {
            let size = d.total_space() as f64;
            let used = size - d.available_space() as f64;
            let mount = d.mount_point().to_string_lossy().trim_end_matches('\\').to_string();
            json!({ "mount": mount, "used_gb": round1(used / 1e9), "size_gb": round1(size / 1e9), "used_pct": round1(used / size * 100.0) })
        })
        .collect();
    let sensors = lhm_sensors().await;
    let find = |ty: &str| {
        sensors.as_ref().and_then(|rows| {
            rows.iter()
                .find(|r| r["SensorType"] == ty && r["Name"].as_str().map(|n| n.to_lowercase().contains("cpu")).unwrap_or(false))
                .and_then(|r| r["Value"].as_f64())
        })
    };
    payload(
        "pc-stats",
        "ok",
        json!({
            "cpu_model": cpu_model,
            "cpu_pct": round1(cpu_pct),
            "cpu_temp_c": find("Temperature").map(round1),
            "cpu_fan_rpm": find("Fan").map(|f| f.round()),
            "cpu_cores": cores,
            "sensors_available": sensors.is_some(),
            "ram_used_gb": round1(ram_used / 1e9),
            "ram_total_gb": round1(ram_total / 1e9),
            "ram_pct": round1(ram_used / ram_total * 100.0),
            "disks": disks,
            "uptime_s": System::uptime(),
            "gpu": gpu(),
        }),
    )
}

pub async fn action(name: &str, _args: &[Value]) -> Result<Value> {
    super::unknown_action(name)
}
