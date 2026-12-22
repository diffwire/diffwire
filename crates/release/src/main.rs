//! Release helpers for `.github/workflows/release.yml`. Every crate inherits the
//! workspace version, so `CARGO_PKG_VERSION` is the app version.

use base64::{Engine, engine::general_purpose::STANDARD as BASE64};
use jiff::{Timestamp, Unit};
use minisign_verify::{PublicKey, Signature};
use serde_json::{Value, json};
use std::{fs, path::Path};

const VERSION: &str = env!("CARGO_PKG_VERSION");
/// The app's Tauri config holds the updater public key the installed app trusts.
const TAURI_CONFIG: &str = include_str!("../../app/tauri.conf.json");
const USAGE: &str = "usage: diffwire-release version | check-tag <tag> | manifest <installer> <owner/repo> <notes-file> <output>";

type Result<T> = std::result::Result<T, Box<dyn std::error::Error>>;

fn main() -> Result<()> {
    let args: Vec<String> = std::env::args().skip(1).collect();
    let args: Vec<&str> = args.iter().map(String::as_str).collect();
    match args.as_slice() {
        ["version"] => {
            println!("{VERSION}");
            Ok(())
        }
        ["check-tag", tag] => Ok(check_tag(tag, VERSION)?),
        ["manifest", installer, repo, notes, output] => write_manifest(
            Path::new(installer),
            repo,
            Path::new(notes),
            Path::new(output),
            &Trust::app()?,
        ),
        _ => Err(USAGE.into()),
    }
}

fn tag(version: &str) -> String {
    format!("v{version}")
}

fn check_tag(tag_name: &str, version: &str) -> std::result::Result<(), String> {
    let expected = tag(version);
    if tag_name == expected {
        Ok(())
    } else {
        Err(format!(
            "Tag {tag_name} does not match the workspace version {version}. \
             Bump [workspace.package] version in Cargo.toml, or tag {expected}."
        ))
    }
}

/// What the installed app accepts: its updater public key and the release version.
struct Trust {
    pubkey: String,
    version: String,
}

impl Trust {
    fn app() -> Result<Self> {
        let config: Value = serde_json::from_str(TAURI_CONFIG)?;
        let pubkey = config["plugins"]["updater"]["pubkey"]
            .as_str()
            .ok_or("tauri.conf.json has no plugins.updater.pubkey")?;
        Ok(Self {
            pubkey: pubkey.to_owned(),
            version: VERSION.to_owned(),
        })
    }

    /// Mirrors the updater with `requireSignedVersion`, so a release signed with the
    /// wrong key or for another version fails here instead of on users' machines.
    fn verify(&self, package: &[u8], signature: &str) -> Result<()> {
        let decode =
            |text: &str| -> Result<String> { Ok(String::from_utf8(BASE64.decode(text.trim())?)?) };
        let key = PublicKey::decode(&decode(&self.pubkey)?)?;
        let signature = Signature::decode(&decode(signature)?)?;
        key.verify(package, &signature, true).map_err(|error| {
            format!("The installer signature does not match the app's updater key: {error}")
        })?;
        let signed = signature
            .trusted_comment()
            .split('\t')
            .find_map(|field| field.strip_prefix("version:"));
        if signed != Some(self.version.as_str()) {
            return Err(format!(
                "The installer was signed for version {}, expected {}.",
                signed.unwrap_or("(none)"),
                self.version
            )
            .into());
        }
        Ok(())
    }
}

/// The updater manifest for a Windows NSIS release hosted on GitHub Releases.
struct Release<'a> {
    version: &'a str,
    repo: &'a str,
    asset: &'a str,
    signature: &'a str,
    notes: &'a str,
    published: Timestamp,
}

impl Release<'_> {
    fn manifest(&self) -> std::result::Result<Value, String> {
        let safe = |name: &str| {
            !name.is_empty()
                && name
                    .chars()
                    .all(|ch| ch.is_ascii_alphanumeric() || "._-".contains(ch))
        };
        if !safe(self.asset) {
            return Err(format!("Unexpected installer file name: {}", self.asset));
        }
        if !self
            .repo
            .split_once('/')
            .is_some_and(|(owner, name)| safe(owner) && safe(name))
        {
            return Err(format!("Expected owner/repo, got: {}", self.repo));
        }
        let signature = self.signature.trim();
        if signature.is_empty() {
            return Err("The installer signature is empty.".into());
        }
        let notes = match self.notes.trim() {
            "" => format!("Diffwire {}", self.version),
            notes => notes.to_owned(),
        };
        let published = self
            .published
            .round(Unit::Second)
            .map_err(|error| error.to_string())?;
        Ok(json!({
            "version": self.version,
            "notes": notes,
            "pub_date": published.to_string(),
            "platforms": {
                "windows-x86_64": {
                    "signature": signature,
                    "url": format!(
                        "https://github.com/{}/releases/download/{}/{}",
                        self.repo,
                        tag(self.version),
                        self.asset
                    ),
                }
            }
        }))
    }
}

fn write_manifest(
    installer: &Path,
    repo: &str,
    notes: &Path,
    output: &Path,
    trust: &Trust,
) -> Result<()> {
    let asset = installer
        .file_name()
        .and_then(|name| name.to_str())
        .ok_or("The installer path has no file name.")?;
    let signature = fs::read_to_string(installer.with_file_name(format!("{asset}.sig")))?;
    trust.verify(&fs::read(installer)?, &signature)?;
    let manifest = Release {
        version: &trust.version,
        repo,
        asset,
        signature: &signature,
        notes: &fs::read_to_string(notes)?,
        published: Timestamp::now(),
    }
    .manifest()?;
    fs::write(output, serde_json::to_string_pretty(&manifest)? + "\n")?;
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    include!("../../app/tests/fixtures/signed_update.rs");

    fn release() -> Release<'static> {
        Release {
            version: "0.2.0",
            repo: "diffwire/releases",
            asset: "Diffwire_0.2.0_x64-setup.exe",
            signature: "c2lnbmF0dXJl\n",
            notes: "Faster refresh\n",
            published: "2026-12-19T10:20:30.456Z".parse().unwrap(),
        }
    }

    fn test_trust(version: &str) -> Trust {
        Trust {
            pubkey: TEST_PUBKEY.into(),
            version: version.into(),
        }
    }

    #[test]
    fn accepts_only_the_workspace_version_tag() {
        assert!(check_tag("v0.2.0", "0.2.0").is_ok());
        for tag in ["0.2.0", "v0.2.1", "v0.2.0-rc.1"] {
            let error = check_tag(tag, "0.2.0").unwrap_err();
            assert!(error.contains("does not match the workspace version 0.2.0"));
        }
    }

    #[test]
    fn accepts_a_prerelease_tag_only_for_that_version() {
        assert!(check_tag("v0.2.0-rc.1", "0.2.0-rc.1").is_ok());
        for tag in ["v0.2.0", "v0.2.0-rc.2", "v0.2.0-rc"] {
            let error = check_tag(tag, "0.2.0-rc.1").unwrap_err();
            assert!(error.contains("does not match the workspace version 0.2.0-rc.1"));
        }
    }

    #[test]
    fn manifest_points_the_nsis_updater_at_the_release_asset() {
        assert_eq!(
            release().manifest().unwrap(),
            json!({
                "version": "0.2.0",
                "notes": "Faster refresh",
                "pub_date": "2026-12-19T10:20:30Z",
                "platforms": {
                    "windows-x86_64": {
                        "signature": "c2lnbmF0dXJl",
                        "url": "https://github.com/diffwire/releases/releases/download/v0.2.0/Diffwire_0.2.0_x64-setup.exe"
                    }
                }
            })
        );
    }

    #[test]
    fn empty_notes_name_the_version() {
        let manifest = Release {
            notes: " \n",
            ..release()
        }
        .manifest()
        .unwrap();
        assert_eq!(manifest["notes"], "Diffwire 0.2.0");
    }

    #[test]
    fn rejects_unsafe_names_and_missing_signatures() {
        for broken in [
            Release {
                asset: "Diffwire 0.2.0.exe",
                ..release()
            },
            Release {
                asset: "../setup.exe",
                ..release()
            },
            Release {
                repo: "diffwire",
                ..release()
            },
            Release {
                repo: "diffwire/releases/extra",
                ..release()
            },
            Release {
                signature: "\n",
                ..release()
            },
        ] {
            assert!(broken.manifest().is_err());
        }
    }

    #[test]
    fn reads_the_app_updater_key() {
        let trust = Trust::app().unwrap();
        assert_eq!(trust.version, VERSION);
        assert!(trust.pubkey.starts_with("dW50cnVzdGVkIGNvbW1lbnQ6"));
    }

    #[test]
    fn verifies_key_payload_and_signed_version() {
        assert!(
            test_trust(SIGNED_VERSION)
                .verify(PAYLOAD, SIGNATURE)
                .is_ok()
        );
        let wrong_version = test_trust("9.9.10").verify(PAYLOAD, SIGNATURE);
        assert!(
            wrong_version
                .unwrap_err()
                .to_string()
                .contains("signed for version 9.9.9")
        );
        let tampered = test_trust(SIGNED_VERSION).verify(b"tampered", SIGNATURE);
        assert!(tampered.unwrap_err().to_string().contains("does not match"));
        let wrong_key = Trust {
            version: SIGNED_VERSION.into(),
            ..Trust::app().unwrap()
        };
        assert!(wrong_key.verify(PAYLOAD, SIGNATURE).is_err());
    }

    #[test]
    fn writes_latest_json_for_a_verified_installer() {
        let temp = tempfile::tempdir().unwrap();
        let dir = temp.path();
        let installer = dir.join("Diffwire_9.9.9_x64-setup.exe");
        fs::write(&installer, PAYLOAD).unwrap();
        fs::write(dir.join("Diffwire_9.9.9_x64-setup.exe.sig"), SIGNATURE).unwrap();
        fs::write(dir.join("notes.md"), "").unwrap();
        let output = dir.join("latest.json");
        let notes = dir.join("notes.md");
        let trust = test_trust(SIGNED_VERSION);
        write_manifest(&installer, "diffwire/releases", &notes, &output, &trust).unwrap();
        let manifest: Value = serde_json::from_str(&fs::read_to_string(&output).unwrap()).unwrap();
        assert_eq!(manifest["version"], SIGNED_VERSION);
        assert_eq!(manifest["notes"], "Diffwire 9.9.9");
        assert_eq!(
            manifest["platforms"]["windows-x86_64"]["signature"],
            SIGNATURE
        );

        fs::write(&installer, b"tampered").unwrap();
        fs::remove_file(&output).unwrap();
        assert!(write_manifest(&installer, "diffwire/releases", &notes, &output, &trust).is_err());
        assert!(!output.exists(), "no manifest for an unverified installer");
    }
}
