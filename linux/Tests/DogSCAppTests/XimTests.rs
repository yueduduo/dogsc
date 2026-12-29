//! These events exercise the same decoder used by GPUI for XIM preedit
//! and commit. A decode error would abort the editor in zed-xim.
use xim_ctext::{compound_text_to_utf8 as decode, utf8_to_compound_text as encode};
#[test]
fn ibus_gb2312_composition_and_commit() {
    assert_eq!(decode(b"\x1b$(AVP9z").unwrap(), "中国");
    assert_eq!(
        decode(b"abc \x1b$(AVPND\x1b(B 123").unwrap(),
        "abc 中文 123"
    );
    assert_eq!(decode(b"\x1b$)A\xd6\xd0\xce\xc4").unwrap(), "中文");
}
#[test]
fn mixed_alphabets_and_clear_preedit() {
    assert_eq!(decode(b"").unwrap(), "");
    assert_eq!(decode(b"\x1b$(BEl5~").unwrap(), "東京");
    assert_eq!(decode(b"\x1b$(C0!").unwrap(), "가");
    let text = "输入测试 🎬 · test";
    assert_eq!(decode(&encode(text)).unwrap(), text);
    assert_eq!(decode(text.as_bytes()).unwrap(), text);
}
#[test]
fn truncated_preedit_never_interrupts_editor() {
    let text = [b"\x1b$(AVP9z\x1b(B".as_slice(), &encode("录屏")].concat();
    for end in 0..=text.len() {
        let _ = decode(&text[..end]).unwrap();
    }
    assert!(decode(b"\x1b$(A!")
        .unwrap()
        .contains(char::REPLACEMENT_CHARACTER));
}
