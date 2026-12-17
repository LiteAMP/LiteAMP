//! Optional Windows x64 offline provisioning tool. Files are verified against
//! the built-in release pins and installed into the specified workspace only.
use liteamp_engine::{Manager, ServiceId};
use std::path::PathBuf;

fn main() -> Result<(), String> {
    let args: Vec<_> = std::env::args_os().skip(1).map(PathBuf::from).collect();
    let [home, archives] = args.as_slice() else {
        return Err("Usage: provision ABSOLUTE_WORKSPACE ARCHIVE_FOLDER".into());
    };
    let mut manager = Manager::open(home.clone())?;
    for id in ServiceId::ALL {
        let archive = archives.join(format!("{}.zip", id.folder()));
        if archive.is_file() {
            manager.install_pinned_archive(id, &archive)?;
            println!("{}: {}", id.name(), id.path(&manager.snapshot().settings));
        }
    }
    Ok(())
}
