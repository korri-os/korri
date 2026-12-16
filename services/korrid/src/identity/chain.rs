//! Vouch chains (ADR 0069): the tags of a vouch, and the check that a
//! chain of vouches ends in a statement that the person key signed.
use super::*;

mod removal;

#[derive(Clone)]
pub(super) struct ParsedOwnerStatement {
    /// The device's own statement or vouch.
    pub(super) event: Event,
    pub(super) status: OwnerStatementStatus,
    /// The person key: the author of a statement, or the person key that
    /// every vouch of a chain names.
    pub(super) owner: String,
    /// The events after the device's own in a vouch chain, up to the
    /// statement the person key signed. Empty for a person-signed statement.
    pub(super) chain: Vec<Event>,
}

impl ParsedOwnerStatement {
    pub(super) fn events(&self) -> impl Iterator<Item = &Event> {
        std::iter::once(&self.event).chain(&self.chain)
    }

    /// One event alone, or a vouch chain as one JSON array of its events.
    pub(super) fn json(&self) -> String {
        if self.chain.is_empty() {
            self.event.as_json()
        } else {
            format!(
                "[{}]",
                self.events()
                    .map(Event::as_json)
                    .collect::<Vec<_>>()
                    .join(",")
            )
        }
    }

    pub(super) fn vouchers(&self) -> Vec<String> {
        match self.chain.split_last() {
            Some((_, between)) => std::iter::once(&self.event)
                .chain(between)
                .map(|event| event.pubkey.to_hex())
                .collect(),
            None => Vec::new(),
        }
    }
}

/// The tags of an owner statement for one device.
pub(super) fn owner_tags(
    device_public_key: &str,
    status: OwnerStatementStatus,
) -> Vec<Vec<String>> {
    vec![
        vec![
            "d".into(),
            format!("{OWNER_EVENT_PREFIX}{device_public_key}"),
        ],
        vec!["device".into(), device_public_key.into()],
        vec!["status".into(), status.as_str().into()],
    ]
}

/// A vouch is today's owner statement with two more tags (ADR 0069): `p`
/// names the person key, and `e` names the voucher's own statement or vouch.
/// Both are single letters, so relays index them and a device can ask for
/// every vouch of one person key.
pub(super) fn vouch_tags(
    device_public_key: &str,
    person_public_key: &str,
    voucher_statement_id: &str,
) -> Vec<Vec<String>> {
    let mut tags = owner_tags(device_public_key, OwnerStatementStatus::Owned);
    tags.push(vec!["p".into(), person_public_key.into()]);
    tags.push(vec!["e".into(), voucher_statement_id.into()]);
    tags
}

/// A vouch chain (ADR 0069): the device's own vouch, then each voucher's
/// vouch, then the statement the person key signed for the last voucher.
/// Each vouch names that person key and, by id, the next event. A chain
/// binds only an owned device; a removal is not a vouch.
pub(super) fn parse_owner_chain(
    bytes: &[u8],
    expected_device_public_key: &str,
) -> Result<ParsedOwnerStatement, IdentityError> {
    let broken = |reason: &str| IdentityError::InvalidEvent(format!("owner chain {reason}"));
    let values: Vec<serde_json::Value> =
        serde_json::from_slice(bytes).map_err(|_| broken("JSON is malformed"))?;
    if values.len() < 2 || values.len() > MAX_OWNER_CHAIN {
        return Err(broken("has the wrong length"));
    }
    let events = values
        .iter()
        .map(|value| parse_owner_event(value.to_string().as_bytes()))
        .collect::<Result<Vec<_>, _>>()?;
    let (root, vouches) = events.split_last().expect("chain length checked");
    let person = root.pubkey.to_hex();
    let mut subject = expected_device_public_key.to_owned();
    for (index, vouch) in vouches.iter().enumerate() {
        let voucher = vouch.pubkey.to_hex();
        let next = &events[index + 1];
        if voucher == person || voucher == subject {
            return Err(broken("has a vouch that is not signed by another device"));
        }
        if event_tags(vouch) != vouch_tags(&subject, &person, &next.id.to_hex()) {
            return Err(broken("is broken or names a different person key"));
        }
        subject = voucher;
    }
    if event_tags(root) != owner_tags(&subject, OwnerStatementStatus::Owned) {
        return Err(broken("does not end in the person key's statement"));
    }
    Ok(ParsedOwnerStatement {
        event: events[0].clone(),
        status: OwnerStatementStatus::Owned,
        owner: person,
        chain: events[1..].to_vec(),
    })
}
