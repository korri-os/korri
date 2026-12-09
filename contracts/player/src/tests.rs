use super::*;

// The spike's own lines (player-spike/player/src/main.rs) decode unchanged.
#[test]
fn spike_commands_decode() {
    assert_eq!(
        decode::<Command>(r#"{"cmd":"load_current","url":"http://a/1","id":"e1"}"#),
        Ok(Command::LoadCurrent { id: "e1".into(), url: "http://a/1".into(), headers: None })
    );
    assert_eq!(decode::<Command>(r#"{"cmd":"seek","pos":30}"#), Ok(Command::Seek { pos: 30.0 }));
    assert_eq!(decode::<Command>(r#"{"cmd":"quit"}"#), Ok(Command::Quit));
}

#[test]
fn spike_events_decode_and_extra_diagnostics_are_ignored() {
    assert_eq!(
        decode::<Event>(r#"{"event":"loaded","id":"e1","dur":12.5,"seekable":true,"load_ms":9,"pool":2}"#),
        Ok(Event::Loaded { id: "e1".into(), dur: Some(12.5), seekable: true })
    );
    assert_eq!(
        decode::<Event>(r#"{"event":"switched","from":"e1","id":"e2","gapless":true}"#),
        Ok(Event::Switched { from: "e1".into(), id: "e2".into(), gapless: true })
    );
    assert_eq!(
        decode::<Event>(r#"{"event":"error","kind":"protocol","message":"bad json"}"#),
        Ok(Event::Error { id: None, kind: "protocol".into(), message: "bad json".into() })
    );
}

#[test]
fn unknown_commands_and_fields_are_refused() {
    assert!(matches!(decode::<Command>(r#"{"cmd":"rewind"}"#), Err(DecodeError::Invalid(_))));
    assert!(matches!(
        decode::<Command>(r#"{"cmd":"seek","pos":1,"relative":true}"#),
        Err(DecodeError::Invalid(_))
    ));
}

#[test]
fn encode_is_one_line() {
    let line = encode(&Command::Play);
    assert_eq!(line, "{\"cmd\":\"play\"}\n");
}

#[test]
fn a_long_line_is_refused_before_parsing() {
    let long = "x".repeat(MAX_MESSAGE_BYTES + 1);
    assert_eq!(decode::<Command>(&long), Err(DecodeError::TooLong));
}

#[test]
fn each_load_round_trips_with_or_without_private_headers() {
    for cmd in ["load_current", "load_next"] {
        for fields in [r#","headers":{"Authorization":"Bearer private"}"#, ""] {
            let line = format!(r#"{{"cmd":"{cmd}","id":"e1","url":"https://audio.test/1"{fields}}}"#);
            let command: Command = decode(&line).unwrap();
            assert_eq!(encode(&command).trim(), line);
            assert!(!format!("{command:?}").contains("private"));
        }
    }
}
