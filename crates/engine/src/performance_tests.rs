//! Repeatable local measurements with throwaway data. No installed services are started.
use crate::Manager;
use std::{fs, hint::black_box, time::Instant};

fn median_us<T>(mut operation: impl FnMut() -> T) -> u128 {
    drop(black_box(operation()));
    let mut samples = [0; 15];
    for elapsed in &mut samples {
        let start = Instant::now();
        let result = black_box(operation());
        *elapsed = start.elapsed().as_nanos();
        drop(result);
    }
    samples.sort_unstable();
    samples[samples.len() / 2] / 1_000
}

#[test]
#[ignore = "local performance measurements, run with --release --ignored --nocapture"]
fn workspace_performance() {
    let temp = tempfile::tempdir().unwrap();
    let home = temp.path().join("workspace");
    let sites = temp.path().join("sites");
    for i in 0..32 {
        let dir = sites.join(format!("candidate-{i}"));
        fs::create_dir_all(&dir).unwrap();
        fs::write(dir.join("index.php"), []).unwrap();
    }
    let mut manager = Manager::open(home.clone()).unwrap();
    manager.cfg.discovery_root = sites.to_string_lossy().into_owned();
    // Placeholder executables exercise the file and port checks without
    // relying on PHP, Apache or databases being installed on the host.
    let bin = home.join("runtime-8.4.0");
    fs::create_dir_all(&bin).unwrap();
    let settings = &mut manager.cfg.settings;
    for (file, path) in [
        ("php", &mut settings.php),
        ("fpm", &mut settings.fpm),
        ("apache", &mut settings.httpd),
        ("mysql", &mut settings.mysqld),
        ("postgres", &mut settings.postgres),
    ] {
        fs::write(bin.join(file), []).unwrap();
        *path = bin.join(file).to_string_lossy().into_owned();
    }
    let mut sample = manager.cfg.current().clone();
    sample.mail = true;
    sample.https = true;
    sample.mysql = true;
    sample.postgresql = true;
    sample.wildcard = true;
    for count in [1, 100, 500] {
        manager.cfg.projects = (0..count)
            .map(|i| {
                let mut p = sample.clone();
                p.id = format!("{i:032x}");
                p.name = format!("Example {i}");
                p.host = format!("site-{i}.localhost");
                p.aliases = vec![format!("alias-{i}.localhost")];
                p
            })
            .collect();
        manager.cfg.selected = manager.cfg.projects.last().unwrap().id.clone();
        manager.cfg.persist(&home).unwrap();
        drop(manager);
        let open = median_us(|| Manager::open(home.clone()).unwrap());
        manager = Manager::open(home.clone()).unwrap();
        let validate = median_us(|| manager.cfg.validate().unwrap());
        let snapshot = median_us(|| manager.snapshot());
        let discovery = median_us(|| {
            let result = manager.discovery_scan().scan().unwrap();
            assert_eq!(result.candidates.len(), 32);
            result
        });
        println!("{count} projects (median µs) open={open} validate={validate} snapshot={snapshot} discovery={discovery}");
    }
}
