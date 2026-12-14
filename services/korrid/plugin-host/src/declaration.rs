//! Plugin ids: `@namespace:name`, each part a lowercase name.

pub fn valid_name(name: &str) -> bool {
    !name.is_empty()
        && name.len() <= 64
        && (name.as_bytes()[0].is_ascii_lowercase() || name.as_bytes()[0].is_ascii_digit())
        && name
            .bytes()
            .all(|c| c.is_ascii_lowercase() || c.is_ascii_digit() || b"-_.".contains(&c))
}

pub fn validate_id(id: &str) -> Result<(), String> {
    let (namespace, name) = id
        .split_once(':')
        .ok_or("plugin ID must be @namespace:name")?;
    if !namespace.strip_prefix('@').is_some_and(valid_name) || !valid_name(name) {
        return Err("plugin ID must be @namespace:name with lowercase names".into());
    }
    Ok(())
}
