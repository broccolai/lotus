use std::io::Write;

use flate2::Compression;
use flate2::write::GzEncoder;
use sha2::{Digest, Sha256};

use super::{Components, FILES, InstallTiming, Manifest, Member, NonZeroU64, Running, fs};

fn components() -> Components {
    Components {
        shell: "11".repeat(32),
        dock: "22".repeat(32),
        settings: "33".repeat(32),
        supervisor_dock: NonZeroU64::MIN,
        dock_settings: NonZeroU64::MIN,
        profile: "44".repeat(32),
        maintenance: "55".repeat(32),
    }
}

#[test]
fn plans_against_each_actual_owner() {
    let host = components();
    let mut dock = host.clone();
    dock.dock = "66".repeat(32);
    dock.supervisor_dock = NonZeroU64::new(2).unwrap();
    let mut next = dock.clone();
    let running = Running {
        host: &host,
        dock: &dock,
        settings: &dock,
        trials: true,
    };
    next.dock_settings = NonZeroU64::new(2).unwrap();
    assert_eq!(running.plan(&next), InstallTiming::NextSignIn);
    next.dock_settings = dock.dock_settings;
    next.dock = "77".repeat(32);
    assert_eq!(running.plan(&next), InstallTiming::NextSignIn);
    next.settings = "88".repeat(32);
    assert_eq!(running.plan(&next), InstallTiming::SettingsAndSignIn);
    next.supervisor_dock = host.supervisor_dock;
    assert_eq!(running.plan(&next), InstallTiming::RestartDock);
    next.shell = "99".repeat(32);
    assert_eq!(running.plan(&next), InstallTiming::RestartDockAndSignIn);
    assert_eq!(
        Running {
            trials: false,
            ..running
        }
        .plan(&next),
        InstallTiming::SettingsAndSignIn
    );
    next.profile = "aa".repeat(32);
    assert_eq!(running.plan(&next), InstallTiming::NextSignIn);
}

fn member(bytes: &[u8]) -> Member {
    use std::fmt::Write as _;
    let mut sha256 = String::new();
    for b in Sha256::digest(bytes) {
        write!(sha256, "{b:02x}").unwrap();
    }
    Member {
        size: NonZeroU64::new(bytes.len() as u64).unwrap(),
        sha256,
    }
}

#[test]
fn exact_archive_only() {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("update.gz");
    let mut gzip = GzEncoder::new(Vec::new(), Compression::fast());
    for name in FILES {
        gzip.write_all(name.as_bytes()).unwrap();
    }
    let mut data = gzip.finish().unwrap();
    fs::write(&path, &data).unwrap();
    let mut manifest = Manifest {
        version: "2.0.0-pre.20".into(),
        platform: "windows-x86_64-26h2".into(),
        channel: "alpha".into(),
        format: 1,
        components: components(),
        files: FILES.map(|name| member(name.as_bytes())),
        archive: member(&data),
    };
    let out = tempfile::tempdir().unwrap();
    manifest.unpack(&path, out.path()).unwrap();
    assert_eq!(
        Manifest::load(out.path(), &manifest.version).unwrap(),
        manifest
    );
    manifest.verify(out.path()).unwrap();
    fs::write(out.path().join(FILES[0]), b"damage").unwrap();
    assert!(manifest.verify(out.path()).is_err());
    let reject = |m: &Manifest| {
        assert!(
            m.unpack(&path, tempfile::tempdir().unwrap().path())
                .is_err()
        );
    };
    manifest.files.swap(0, 1);
    reject(&manifest);
    manifest.files.swap(0, 1);
    data.push(0);
    fs::write(&path, &data).unwrap();
    reject(&manifest);
    manifest.archive = member(&data);
    reject(&manifest);
    data.truncate(data.len() - 5);
    fs::write(&path, &data).unwrap();
    manifest.archive = member(&data);
    reject(&manifest);
}
