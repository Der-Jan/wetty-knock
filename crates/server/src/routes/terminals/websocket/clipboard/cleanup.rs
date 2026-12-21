//! Sweep bind-mounted uploads left behind by a previous process.
use std::fs;
use std::io;
use std::path::Path;
use std::time::{Duration, SystemTime};

use super::{MOUNT, RETENTION, configured_host_path, valid_host_path};
use crate::shutdown::Shutdown;

pub(crate) fn start_cleanup(shutdown: Shutdown) {
    if !configured_host_path().is_some_and(|path| valid_host_path(&path)) {
        return;
    }
    tokio::spawn(async move {
        // The first tick runs at startup, even when no browser connects.
        let mut timer = tokio::time::interval(Duration::from_secs(5 * 60));
        timer.set_missed_tick_behavior(tokio::time::MissedTickBehavior::Delay);
        let stopping = shutdown.wait();
        tokio::pin!(stopping);
        loop {
            tokio::select! {
                () = &mut stopping => break,
                _ = timer.tick() => {
                    let result = tokio::task::spawn_blocking(|| sweep(Path::new(MOUNT), SystemTime::now())).await;
                    if let Err(err) = result.map_err(io::Error::other).and_then(|r| r) {
                        tracing::warn!(%err, "could not clean up expired clipboard uploads");
                    }
                }
            }
        }
    });
}

fn upload_name(name: &str) -> bool {
    let Some(id) = name
        .strip_prefix("wetty-clipboard-")
        .and_then(|s| s.strip_suffix(".png").or_else(|| s.strip_suffix(".jpg")))
    else {
        return false;
    };
    id.len() == 32 && id.bytes().all(|c| matches!(c, b'0'..=b'9' | b'a'..=b'f'))
}

fn remove_expired(entry: &fs::DirEntry, now: SystemTime) -> io::Result<()> {
    if !entry.file_name().to_str().is_some_and(upload_name) {
        return Ok(());
    }
    // DirEntry::metadata does not follow symlinks.
    let metadata = entry.metadata()?;
    if metadata.is_file()
        && now
            .duration_since(metadata.modified()?)
            .is_ok_and(|age| age >= RETENTION)
    {
        fs::remove_file(entry.path())?;
    }
    Ok(())
}

fn sweep(directory: &Path, now: SystemTime) -> io::Result<()> {
    for entry in fs::read_dir(directory)? {
        if let Err(err) = entry.and_then(|e| remove_expired(&e, now))
            && err.kind() != io::ErrorKind::NotFound
        {
            tracing::warn!(%err, "could not check or remove clipboard upload");
        }
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::os::unix::fs::{DirBuilderExt, symlink};

    #[test]
    fn only_removes_expired_regular_uploads_in_the_mount_root() -> io::Result<()> {
        let mut random = [0; 16];
        getrandom::fill(&mut random).map_err(|_| io::ErrorKind::Other)?;
        let dir =
            std::env::temp_dir().join(format!("wetty-test-{:032x}", u128::from_be_bytes(random)));
        fs::DirBuilder::new().mode(0o700).create(&dir)?;
        let now = SystemTime::now();
        let old = now - RETENTION - Duration::from_secs(60);
        let upload = |id: u8, ext: &str| dir.join(format!("wetty-clipboard-{id:032x}.{ext}"));
        let png = upload(1, "png");
        let jpg = upload(2, "jpg");
        let recent = upload(3, "png");
        let link = upload(4, "jpg");
        let other = dir.join("wetty-clipboard-keep.png");
        let nested = upload(5, "png");
        fs::create_dir(&nested)?;
        let child = nested.join("wetty-clipboard-0123456789abcdef0123456789abcdef.png");
        for file in [&png, &jpg, &other, &child] {
            fs::File::create(file)?.set_modified(old)?;
        }
        fs::File::create(&recent)?.set_modified(now - RETENTION + Duration::from_secs(60))?;
        symlink(&other, &link)?;
        sweep(&dir, now)?;
        assert!(!png.exists() && !jpg.exists());
        assert!(recent.exists() && other.exists() && child.exists() && link.is_symlink());
        sweep(&dir, now + RETENTION + Duration::from_secs(60))?;
        assert!(!recent.exists());
        assert!(other.exists() && child.exists() && link.is_symlink());
        fs::remove_dir_all(dir)
    }
}
