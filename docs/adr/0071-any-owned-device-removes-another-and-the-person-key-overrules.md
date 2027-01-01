# Any owned device removes another, and the person key overrules

**Owner decision, 2026-11-16.**

Any device the person owns can remove another owned device. The person key
can undo a removal. When a device is removed, the devices it vouched for stay
owned, as far as the remover knows.

The reason: when a device is stolen, the person must be able to remove it at
once from whatever device is in their hand. Reaching the cold person key
(ADR 0069) every time would make that slow.

A removal is the owner statement with status "revoked", signed by the
removing device's key. It lists the devices that the removed device had
vouched for, as far as the remover knows. Any other vouch from the removed
device is invalid. A device sets its own timestamps, so without that list a
removed device could sign a vouch dated before its removal. A removal also
carries what a vouch carries: the person key it belongs to and the id of the
remover's own statement or vouch, so a peer can check that the remover is
owned. That last part is an agent's choice (2026-11-16); the owner may
overturn it.

The person key undoes a removal by signing a newer owner statement with status
"owned" for that device. That statement overrides removals signed by devices.
A removal signed by the person key stays final, as today (owner decisions,
2026-11-16).

## Considered options

- **Only the person key removes.** Safe from a thief. Rejected: it needs the
  cold key even to retire an old device.
- **Removal also removes the devices it vouched for**, or asks the person to
  review each of them. Rejected by the owner as more than the common case needs.
- **Accept that a removed device can back-date vouches.** Rejected: a thief
  would keep a way to add devices.
- **A separate undo record that names the removal.** Rejected: one more record
  kind, where a newer owner statement does the same.

## Consequences

- A thief who holds an owned device can remove the person's other devices
  until the person uses the person key to undo it.
- A device that a thief vouched for stays owned when the stolen device is
  removed, if the remover knew of it. The person must remove it on its own.
- A vouch that the remover had not seen yet becomes invalid. That device must
  join again.
- Today only the person key signs a revocation, and it is final. A removal
  signed by a device is new, and the person key can undo it.

## Implementation, 2026-12-16

`korri devices remove DEVICE_KEY` signs a removal on the device where it
runs (`services/korrid/src/federation/removal.rs`). The removal event has a
vouch's tags with status "revoked": `d`, `device`, `status`, `p` (the person
key) and `e` (the remover's own statement or vouch). Devices keep it with the
remover's chain, as one JSON array, beside the person-signed revocations
(`identity/authorization-revocations`). The remover publishes it again on
every discovery pass, and other devices read it with the vouches, by `p`.

A newer owner statement that the person key signed for the device overrules
the removal; a vouch never does (`services/korrid/src/authorization/standing.rs`).
A removal dated more than the clock skew in the future is refused.

Signed times are whole seconds, and the lower event id wins an equal second. So
a removal is dated at least one second after the statement or vouch it ends
(2027-01-01). When that is beyond the clock skew, the removal fails with an
error and the device stays.

The list of the removed device's vouches that stay owned is not built: its
tag is not decided. Until it is, a removed voucher still ends every chain
that passes through it, and korrid refuses to remove a device that vouched
for another known device.
