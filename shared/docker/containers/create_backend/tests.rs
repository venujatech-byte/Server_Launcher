//! Regression tests for image choices, create arguments, and safe defaults.

use super::*;

#[test]
fn installed_images_require_json_and_list_each_tag_once() {
    let rows = r#""z:v1"
"<none>:<none>"
"registry:5000/app:v2"
"z:v1""#;
    assert_eq!(tagged_images(rows).unwrap(), ["registry:5000/app:v2", "z:v1"]);
    assert!(tagged_images("").unwrap().is_empty());
    assert!(tagged_images("bad row").is_err());
    assert!(tagged_images(r#""--force""#).is_err());
}

#[test]
fn selected_image_is_passed_by_digest() {
    let id = format!("sha256:{}", "a".repeat(64));
    let mut form = Create::from_image(id.clone(), "app:latest".into());
    form.name = "fixture".into();
    assert_eq!(form.flags(false).unwrap().0.last(), Some(&id));
}

#[test]
fn create_defaults_to_loopback_and_read_only_mounts() {
    let mut create = Create {
        image: "nginx:latest".into(),
        name: "fixture".into(),
        ports: vec![Port {
            host: "8080".into(),
            container: "80".into(),
            ..Port::new()
        }],
        mounts: vec![Mount {
            source: "/tmp/fixture".into(),
            destination: "/data".into(),
            ..Mount::default()
        }],
        ..Create::default()
    };
    create.environment.push_str("APP_VALUE=fixture value\n");
    let (flags, environment) = create.flags(false).unwrap();
    assert_eq!(environment.as_str(), "APP_VALUE=fixture value\n");
    assert!(!flags.iter().any(|flag| flag.contains("fixture value")));
    assert!(flags.iter().any(|flag| flag == "127.0.0.1:8080:80/tcp"));
    assert!(flags
        .iter()
        .any(|flag| flag == "type=bind,src=/tmp/fixture,dst=/data,readonly"));
    assert!(flags.ends_with(&["--".into(), "nginx:latest".into()]));
    create.ports[0].host = "65536".into();
    assert!(create.flags(false).is_err());
}
