//! Medición de los caminos calientes del panel sobre proyectos reales.
//!
//! `cargo run --release --example bench -- <carpeta> [<carpeta>…]`
use dev_command_center_lib::{disk, github::GitHubService, probe, scanner};
use std::path::PathBuf;
use std::time::Instant;

fn measure<T>(label: &str, rounds: usize, mut operation: impl FnMut() -> T) {
    let mut samples: Vec<f64> = (0..rounds)
        .map(|_| {
            let start = Instant::now();
            std::hint::black_box(operation());
            start.elapsed().as_secs_f64() * 1000.0
        })
        .collect();
    let first = samples[0];
    samples.sort_by(f64::total_cmp);
    println!("{label:<34} primera {first:>10.3} ms   mediana {:>10.3} ms", samples[samples.len() / 2]);
}

fn main() {
    let roots: Vec<PathBuf> = std::env::args().skip(1).map(PathBuf::from).collect();
    measure("puertos en escucha", 9, probe::detect_all_listening_ports);
    measure("escaneo de todos los proyectos", 9, || {
        roots.iter().filter_map(|root| scanner::scan_project(root).ok()).count()
    });
    measure("git status de todos", 5, || {
        roots.iter().filter_map(|root| GitHubService::get_project_git_status(root, None).ok()).count()
    });
    measure("tamaño en disco de todos", 3, || {
        roots.iter().filter_map(|root| disk::disk_report("bench", root).ok()).map(|report| report.total_bytes).sum::<u64>()
    });
    for root in &roots {
        if let Ok(report) = disk::disk_report("bench", root) {
            println!("  {:<28} {:>14}", root.file_name().unwrap_or_default().to_string_lossy(), report.total_bytes);
        }
    }
}
