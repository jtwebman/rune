use super::families;

#[test]
fn every_target_has_its_family() {
    for (unix, vendor, os, family) in [
        (true, "apple", "macos", Some("apple")),
        (true, "apple", "ios", Some("apple")),
        (true, "apple", "tvos", Some("apple")),
        (true, "unknown", "linux", Some("desktop_unix")),
        (true, "unknown", "freebsd", Some("desktop_unix")),
        (true, "unknown", "android", None),
        (false, "pc", "windows", None),
        (false, "unknown", "unknown", None),
    ] {
        assert_eq!(families(unix, vendor, os), family, "{os}");
    }
}
