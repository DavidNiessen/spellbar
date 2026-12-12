//! The credential store of a real desktop session. Ignored by default; run with
//! `cargo test -p spellbar-platform --test secrets -- --ignored`.

use spellbar_platform::secrets::Secrets;

#[test]
#[ignore = "needs a desktop session with a credential store"]
fn secrets_round_trip() {
    let secrets = Secrets::new("spellbar-platform-test");
    let name = format!("round-trip-{}", std::process::id());
    secrets.delete(&name).expect("delete before");
    assert_eq!(secrets.get(&name).expect("get missing"), None);
    let secret = [0u8, 1, 2, 255, 0, 7];
    secrets.set(&name, &secret).expect("set");
    assert_eq!(secrets.get(&name).expect("get"), Some(secret.to_vec()));
    secrets.set(&name, b"replaced").expect("replace");
    assert_eq!(secrets.get(&name).expect("get"), Some(b"replaced".to_vec()));
    secrets.delete(&name).expect("delete");
    assert_eq!(secrets.get(&name).expect("get deleted"), None);
}
