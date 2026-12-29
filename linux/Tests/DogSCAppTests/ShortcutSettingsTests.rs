use super::{matches_query, normalized, REFERENCE};

#[test]
fn shortcut_search_uses_the_current_chord_group_and_localized_action() {
    let matches = |query: &str| {
        matches_query(
            &normalized(query),
            "播放与浏览",
            "播放或暂停",
            "Ctrl+Shift+Y",
        )
    };
    for term in [
        " ",
        "暂停",
        "浏览",
        " Control + Shift + y ",
        "shift+y",
        "CTRL+",
    ] {
        assert!(matches(term), "{term}");
    }
    assert!(!matches("Ctrl+Y"));
    assert!(!matches("Space"));
    assert!(matches_query("space", "播放与导航", "播放 / 暂停", "空格"));
}

#[test]
fn shortcut_reference_has_unique_key_labels_and_allows_lookup_by_punctuation() {
    let mut keys = std::collections::HashSet::new();
    for &(group, title, label) in REFERENCE {
        assert!(keys.insert(normalized(label)));
        assert!(matches_query(&normalized(label), group, title, label));
        assert!(crate::workspace::bindings::ENTRIES
            .iter()
            .all(|e| e.default != label));
    }
    assert!(keys.contains("ctrl+/"));
    assert!(keys.contains("ctrl++"));
    assert!(keys.contains("ctrl+-"));
}
