use super::*;
use serde_json::json;

#[test]
fn release_notes_reach_the_ui_with_or_without_a_russian_translation() {
    let mut manifest = json!({
        "version": "1.2.3",
        "notes": "### Search\n\n- **New** filters",
        "platforms": {
            "linux-x86_64-deb": {
                "url": "https://updates.example/test.deb",
                "signature": "fixture"
            }
        }
    });
    let offer = |manifest: &serde_json::Value| {
        let release: tauri_plugin_updater::RemoteRelease =
            serde_json::from_value(manifest.clone()).unwrap();
        serde_json::to_value(Available::from_manifest(
            &release.version.to_string(),
            release.notes.as_deref(),
            manifest,
        ))
        .unwrap()
    };
    let mut expected = json!({"version": "1.2.3", "notes": manifest["notes"], "notesRu": ""});
    assert_eq!(offer(&manifest), expected);
    manifest["notesRu"] = json!({"invalid": true});
    assert_eq!(offer(&manifest), expected);
    manifest["notesRu"] = json!("### Поиск\n\n- **Новые** фильтры");
    expected["notesRu"] = manifest["notesRu"].clone();
    assert_eq!(offer(&manifest), expected);
}

#[test]
fn embedded_channel_cannot_be_overridden_or_completed_at_runtime() {
    let embedded = "https://updates.example/stable.json";
    let channel = Channel::load(Some(embedded), Some("embedded-key"), || {
        panic!("runtime override")
    })
    .unwrap()
    .unwrap();
    assert_eq!(channel.endpoint.as_str(), embedded);
    assert_eq!(channel.public_key, "embedded-key");
    assert!(Channel::load(Some(embedded), None, || panic!("runtime key used")).is_err());
    assert!(Channel::load(None, Some("key"), || panic!("runtime URL used")).is_err());
    assert!(Channel::load(Some(embedded), Some(" "), || panic!("runtime key used")).is_err());
}

#[test]
fn unbound_build_requires_a_complete_secure_deployment_channel() {
    assert!(
        Channel::load(None, None, || (None, None))
            .unwrap()
            .is_none()
    );
    let channel = Channel::load(Some(""), Some(""), || {
        (
            Some("https://local.example/stable".into()),
            Some("local-key".into()),
        )
    })
    .unwrap()
    .unwrap();
    assert_eq!(channel.public_key, "local-key");
    assert!(Channel::load(None, None, || (None, Some("key".into()))).is_err());
    assert!(
        Channel::load(None, None, || (
            Some("https://local.example/".into()),
            Some(" ".into())
        ))
        .is_err()
    );
    for url in [
        "http://localhost/stable",
        "file:///tmp/stable",
        "https://name:key@updates.example/stable",
    ] {
        assert!(!https_url(&Url::parse(url).unwrap()));
        assert!(Channel::load(Some(url), Some("key"), || (None, None)).is_err());
    }
}

#[test]
fn only_newer_stable_semver_precedence_is_eligible() {
    let current = Version::parse("1.2.0+7").unwrap();
    for version in ["1.1.99", "1.2.0", "1.2.0+8", "1.3.0-beta.1", "2.0.0-rc.3"] {
        assert!(
            !newer_stable(&current, &Version::parse(version).unwrap()),
            "{version}"
        );
    }
    assert!(newer_stable(&current, &Version::parse("1.2.1").unwrap()));
    assert!(newer_stable(
        &Version::parse("1.2.0-rc.1").unwrap(),
        &Version::parse("1.2.0").unwrap()
    ));
}

#[test]
fn installation_requires_a_current_offer_and_single_exclusive_operation() {
    assert!(confirm(None, "1.2.1").is_err());
    assert!(confirm(Some("1.2.1"), "1.2.0").is_err());
    assert!(confirm(Some("1.2.1+4"), "1.2.1+5").is_err());
    confirm(Some("1.2.1"), "1.2.1").unwrap();
    let updates = Updates {
        channel: Ok(None),
        pending: Default::default(),
        closing: Default::default(),
    };
    let operation = updates.acquire().unwrap();
    assert!(updates.acquire().is_err());
    drop(operation);
    assert!(updates.acquire().is_ok());
}

#[test]
fn native_exit_and_native_install_cannot_start_over_each_other() {
    let updates = Updates::default();
    let applying = updates.protect_install().unwrap();
    assert!(!updates.allow_exit(|| true));
    drop(applying);
    // Saving a recording can reject the exit while leaving the updater usable.
    assert!(!updates.allow_exit(|| false));
    assert!(updates.protect_install().is_ok());
    // An exit accepted during download prevents a late installer from starting.
    assert!(updates.allow_exit(|| true));
    assert!(updates.protect_install().is_err());
    assert!(updates.allow_exit(|| unreachable!()));
}

#[test]
fn bundled_plugin_configuration_enforces_version_bound_signatures() {
    let config: serde_json::Value =
        serde_json::from_str(include_str!("../../tauri.conf.json")).unwrap();
    let updater: tauri_plugin_updater::Config =
        serde_json::from_value(config["plugins"]["updater"].clone()).unwrap();
    assert!(updater.require_signed_version);
    assert!(!updater.dangerous_accept_invalid_certs);
    assert!(!updater.dangerous_accept_invalid_hostnames);
    assert!(!updater.dangerous_insecure_transport_protocol);
}
