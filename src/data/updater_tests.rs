//! Unit tests for data/updater.rs.

use super::*;
use ed25519_dalek::{Signer, SigningKey};

const LIST: &str = "aa11  PawPal-1.5.0-macOS.dmg\nbb22  PawPal-1.5.0-Windows-Setup.exe\n";

#[test]
fn only_what_the_right_key_signed_is_trusted() {
    let maker = SigningKey::from_bytes(&[7; 32]);
    let (key, signature) = (maker.verifying_key().to_bytes(), maker.sign(LIST.as_bytes()).to_bytes());
    let look = |list: &str, signature: &[u8], name: &str| signed_checksum(list.as_bytes(), signature, &key, name);
    assert_eq!(look(LIST, &signature, "PawPal-1.5.0-macOS.dmg"), Some("aa11".into()));
    assert_eq!(look(LIST, &signature, "PawPal-1.5.0-Windows-Setup.exe"), Some("bb22".into()));
    assert_eq!(look(LIST, &signature, "PawPal-1.6.0-macOS.dmg"), None, "an older release's list, passed off as a newer one's");
    assert_eq!(look(&LIST.replace("aa11", "cc33"), &signature, "PawPal-1.5.0-macOS.dmg"), None, "changed after it was signed");
    let other = SigningKey::from_bytes(&[8; 32]).sign(LIST.as_bytes()).to_bytes();
    for bad in [&other[..], &signature[..63], &[0; 64], &[]] { assert_eq!(look(LIST, bad, "PawPal-1.5.0-macOS.dmg"), None) }
}

#[test]
fn the_key_in_the_app_is_a_real_one() {
    // What comes before an Ed25519 key in such a file.
    assert_eq!(PUBLIC_KEY[..12], [0x30, 0x2a, 0x30, 0x05, 0x06, 0x03, 0x2b, 0x65, 0x70, 0x03, 0x21, 0x00]);
    let key = PUBLIC_KEY.last_chunk().unwrap();
    assert!(VerifyingKey::from_bytes(key).is_ok_and(|k| !k.is_weak()));
    // What packaging/sign-release.sh made of version 1.4.0's disk image.
    let sum = "e6a509a4484d6cece410c1d885198413b8d2045121c12801c4ba3c71ae44440b";
    let signature = "9080dea10a6f38b430c047abc53f417a1aebf3aee5c3f0434a56b21eb29bf5403e34b7551f4d97e2fdd7e25ebdcc3328e0233cfb8d2d546d3117d84296411009";
    let signature: Vec<u8> = (0..64).map(|i| u8::from_str_radix(&signature[i * 2..i * 2 + 2], 16).unwrap()).collect();
    let list = format!("{sum}  PawPal-1.4.0-macOS.dmg\n");
    assert_eq!(signed_checksum(list.as_bytes(), &signature, key, "PawPal-1.4.0-macOS.dmg").as_deref(), Some(sum));
}

#[test]
fn a_file_is_checked_as_sha256sum_does() {
    let file = std::env::temp_dir().join(format!("pawpal-checksum-{}", std::process::id()));
    std::fs::write(&file, "hello\n").unwrap();
    assert_eq!(checksum(&file).unwrap(), "5891b5b522d5df086d0ff0b110fbd9d21bb4fc7163af34d08286a2e846f6be03");
    std::fs::remove_file(file).unwrap();
}

#[test]
fn an_odd_version_is_never_fetched() {
    for v in ["", "1.5.0/../../x", "1.5.0-beta", "latest"] { assert!(fetch(v).is_err_and(|e| e.contains("version number")), "{v:?}") }
}

#[test]
fn a_build_that_was_not_installed_is_left_alone() { assert!(!can_install()) }

#[cfg(target_os = "macos")]
mod mac {
    use super::super::os::*;
    use std::path::{Path, PathBuf};

    #[test]
    fn the_app_is_found_unless_it_runs_from_a_temporary_place() {
        let at = |p: &str| bundle(Path::new(p));
        assert_eq!(at("/Applications/PawPal.app/Contents/MacOS/PawPal"), Some(PathBuf::from("/Applications/PawPal.app")));
        assert_eq!(at("/Volumes/PawPal/PawPal.app/Contents/MacOS/PawPal"), None);
        assert_eq!(at("/private/var/folders/x/T/AppTranslocation/1-2/d/PawPal.app/Contents/MacOS/PawPal"), None);
        assert_eq!(at("/Users/me/pawpal/target/release/pawpal"), None);
        assert_eq!(at("/pawpal"), None);
    }

    /// Downloads a release that's out and unpacks it, so it's only run by hand.
    #[test]
    #[ignore]
    fn a_real_disk_image_is_unpacked() {
        let folder = std::env::temp_dir().join(format!("pawpal-image-{}", std::process::id()));
        std::fs::create_dir(&folder).unwrap();
        let image = folder.join("x.dmg");
        let url = |v: &str| format!("https://github.com/anggiedwarsa/pawpal/releases/download/v{v}/PawPal-{v}-macOS.dmg");
        assert_eq!(crate::data::web::download(&url("0.0.0"), &image, 100_000_000), Err(crate::data::web::Failure::Status(404)));
        assert!(crate::data::web::download(&url("1.4.0"), &image, 1000).is_err(), "bigger than allowed");
        crate::data::web::download(&url("1.4.0"), &image, 100_000_000).unwrap();
        assert_eq!(super::checksum(&image).unwrap(), "e6a509a4484d6cece410c1d885198413b8d2045121c12801c4ba3c71ae44440b");
        // This test isn't an app itself, which is only noticed once everything else is fine.
        assert_eq!(prepare(&image, &folder, "1.4.0").err().as_deref(), Some("PawPal was moved."));
        assert!(folder.join("new.app/Contents/MacOS/PawPal").exists());
        assert_eq!(std::fs::read_dir(folder.join("image")).unwrap().count(), 0, "the image is let go again");
        std::fs::remove_dir_all(folder.join("new.app")).unwrap();
        std::fs::remove_dir(folder.join("image")).unwrap();
        assert!(prepare(&image, &folder, "9.9.9").is_err_and(|e| e.contains("another version")));
        clear(&folder);
        assert!(!folder.exists());
    }

    #[test]
    fn the_new_app_takes_the_old_ones_place_or_nothing_changes() {
        let dir = std::env::temp_dir().join(format!("pawpal-trade-{}", std::process::id()));
        let (app, new, old) = (dir.join("PawPal.app"), dir.join("new.app"), dir.join("old.app"));
        for (d, text) in [(&app, "1"), (&new, "2")] {
            std::fs::create_dir_all(d).unwrap();
            std::fs::write(d.join("v"), text).unwrap();
        }
        let version = |d: &Path| std::fs::read_to_string(d.join("v")).unwrap();
        trade(&app, &new, &old).unwrap();
        assert_eq!((version(&app), version(&old)), ("2".into(), "1".into()));
        std::fs::remove_dir_all(&old).unwrap();
        assert!(trade(&app, &new, &old).is_err(), "there's no new one anymore");
        assert_eq!(version(&app), "2", "the app is back where it was");
        std::fs::remove_dir_all(dir).unwrap();
    }
}
