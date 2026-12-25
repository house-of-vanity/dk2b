pub fn hero_title(id: &str) -> String {
    if id == "bex" {
        return "Bex & Bogg".into();
    }
    id.split('_')
        .filter_map(|word| {
            let mut chars = word.chars();
            Some(chars.next()?.to_uppercase().collect::<String>() + chars.as_str())
        })
        .collect::<Vec<_>>()
        .join(" ")
}
