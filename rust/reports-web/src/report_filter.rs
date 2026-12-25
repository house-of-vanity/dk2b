use std::collections::BTreeMap;

pub(crate) fn reporter_key(nickname: Option<&str>) -> String {
    nickname.unwrap_or_default().trim().to_lowercase()
}
pub(crate) fn reporters<'a>(
    names: impl Iterator<Item = Option<&'a str>>,
) -> BTreeMap<String, String> {
    let mut out = BTreeMap::new();
    for name in names {
        let label = name.unwrap_or_default().trim();
        out.entry(reporter_key(name))
            .or_insert_with(|| label.to_owned());
    }
    out
}
pub(crate) fn game_label(id: &str) -> &str {
    match id {
        "dota2" => "Dota 2",
        "ravenswatch" => "Ravenswatch",
        other => other,
    }
}
pub(crate) fn game_badge(id: &str) -> (&'static str, [u8; 3]) {
    match id {
        "dota2" => ("D2", [164, 65, 48]),
        "ravenswatch" => ("RW", [99, 76, 150]),
        _ => ("?", [70, 81, 87]),
    }
}
pub(crate) struct Fields<'a> {
    pub nickname: Option<&'a str>,
    pub hero: &'a str,
    pub game: &'a str,
    pub comment: &'a str,
    pub match_id: &'a str,
}
pub(crate) fn matches_filter(
    entry: Fields<'_>,
    search: &str,
    game: &str,
    reporter: Option<&str>,
) -> bool {
    if !game.is_empty() && entry.game != game {
        return false;
    }
    if reporter.is_some_and(|r| reporter_key(entry.nickname) != r) {
        return false;
    }
    let search = search.trim().to_lowercase();
    if search.is_empty() {
        return true;
    }
    let haystack = format!(
        "{} {} {} {} {} {} {}",
        entry.nickname.unwrap_or_default(),
        entry.hero,
        crate::review::entity_name(entry.hero),
        entry.game,
        game_label(entry.game),
        entry.comment,
        entry.match_id
    )
    .to_lowercase();
    search
        .split_whitespace()
        .all(|term| haystack.contains(term))
}

#[cfg(test)]
mod tests {
    use super::*;
    fn row<'a>(nickname: Option<&'a str>, game: &'a str) -> Fields<'a> {
        Fields {
            nickname,
            game,
            hero: "npc_dota_hero_witch_doctor",
            comment: "a good win",
            match_id: "321",
        }
    }
    #[test]
    fn reporter_and_game_and_search_are_intersected() {
        assert!(matches_filter(
            row(Some(" UltraDesu "), "dota2"),
            "witch win",
            "dota2",
            Some("ultradesu")
        ));
        assert!(!matches_filter(
            row(Some(" UltraDesu "), "ravenswatch"),
            "witch win",
            "dota2",
            Some("ultradesu")
        ));
        assert!(!matches_filter(
            row(Some("Ultra"), "dota2"),
            "witch win",
            "dota2",
            Some("ultradesu")
        ));
        assert!(!matches_filter(
            row(Some("UltraDesu"), "dota2"),
            "missing",
            "dota2",
            Some("ultradesu")
        ));
        assert!(matches_filter(row(None, "dota2"), "321", "", Some("")));
        assert!(!matches_filter(
            row(Some("Ultra"), "dota2"),
            "",
            "",
            Some("")
        ));
        assert!(matches_filter(row(Some("Ultra"), "dota2"), "", "", None));
    }
    #[test]
    fn names_are_deduplicated_and_unknown_remains_selectable() {
        let names = reporters(
            [
                Some("Ковальски"),
                Some(" ковальски "),
                None,
                Some(" "),
                Some("Ultra"),
            ]
            .into_iter(),
        );
        assert_eq!(names.len(), 3);
        assert_eq!(
            names.get("ковальски").map(String::as_str),
            Some("Ковальски")
        );
        assert_eq!(names.get("").map(String::as_str), Some(""));
        assert_ne!(game_badge("dota2"), game_badge("ravenswatch"));
    }
}
