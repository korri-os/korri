---
status: accepted
---

# A device shows a peer's facts and art for content it does not hold

**Owner decisions, 2026-11-20.** These decisions settle the questions that
[ADR 0067](0067-a-device-uses-its-own-metadata-first-and-a-peers-when-it-has-none.md)
left open, which are how a peer's fact reaches a device and which peer wins.
The decisions apply that ADR to the art of
[ADR 0091](0091-art-comes-in-layers-of-sources-and-surfaces-choose-measured-pictures.md).

## What exists today

Read on main at `bd53e732d`.

- The surface model builds a peer's game with no art, no system and no cover
  (`services/korrid/src/surface/model.rs` :230, "A peer's copy has no cover
  here"). Only `Entry::LocalGame` fills `media` and `coverArtUrl`.
- The surface host already reads a stored image through
  `/game-assets-object` (`services/korrid/src/lib.rs` :5830). The doc comment
  of that route calls it "the local twin of the peer's object routes
  (`saves/peer/object_route.rs`)".
- An art pass covers only the games the device holds (ADR 0032).

## Decision

### What a peer supplies

- The slice covers every fact in ADR 0067, not only art.
- Example facts are the system, the public ids (ADR 0090), the title, and the
  stored pictures, logos and icons with their measured sizes.
- The device's own fact still wins, one fact at a time (ADR 0067).

### How art reaches the device

- korrid reads a peer's image when a surface first shows it. korrid then
  caches the image on the device, keyed by content hash.
- Later views read the local copy. The copy still shows when the peer is
  offline.
- The cache is bounded by a fixed cap of 512 MiB on each device. When the
  cap is reached, korrid removes the image that was shown least recently.
  The number is a starting value. No measurement backs it.
- The surface still talks only to its own korrid. That korrid fetches from
  the peer over peer RPC (AGENTS.md).

### Which peer wins

- **Art:** korrid pools the candidates of every reachable peer that holds the
  game. The surface picks by measured shape and resolution, the same rule that
  ADR 0091 gives for local art plugins. No peer has priority.
- **Single-value facts** (system, title): the peer whose copy the card
  launches supplies the fact. Facts from different peers are not mixed on one
  card.

### Who fetches art

- An art pass stays limited to the games the device holds. A device does not
  ask its own art plugins about a game that only a peer holds.
- Each game is then fetched once, by its holder, with the holder's key.

### Art stays private

- Art moves only between devices of one owner's federation. It never passes
  through `@korri` infrastructure (ADR 0091, ADR 0042).

### Play history is out of scope

- Play history belongs to the person, not to a device: "The play history
  should be an abstraction away from the hardware."
- It is its own piece of work, designed together with save sync. This slice
  does not change it.

## Unresolved

**Resolved 2026-12-05** (issue #584). Each answer is extracted from an
existing producer, consumer or treaty where one exists. Three names are new:
the route `/peer-game-assets-object`, the folder `peer-blobs/` and the
constant `PEER_ART_CACHE_CAP_BYTES`. The owner chose the folder
`game-assets/peer-blobs/` on 2026-12-05. The route and constant names are
modelled on `/peer-saves-object` and `blobs/`.

- **The operation that lists a peer's facts and media.** No new operation.
  The existing `app.catalog.snapshot` already reaches every peer. Its `Game`
  gains four optional fields, copied with the names, serde attributes and
  types of `LocalGame` (`services/korrid/src/launcher/types.rs`): `system`,
  `systemId`, `coverAssetId` and `media` (`LocalGameMedia`). A holder fills
  them from the same producers as its own library, in both modes: a brain in
  `brain_local_catalog` from `local_games_with_cover_assets`, and a host from
  the routes its catalog already resolved and, by playable id, from the
  stored art (`launcher::stored_art`). A caller that is not the holder's owner
  (a pass holder with the stream scope) gets no `coverAssetId` and no
  `media`, as it gets no play statistics. Public ids (ADR 0090) are not
  added: `SurfaceGame` has no field for them, and nothing on a device that
  does not hold the game reads them.
- **How the bytes move.** The existing request `app.game-assets.object`
  (`GameAssetObjectRequest { assetId }`) on a new peer object route,
  `POST /peer-game-assets-object`. It is the twin of `/peer-saves-object`: the
  same signed envelope, authentication, nonce and replay guard. It accepts a
  device of the holder's owner only, it is refused on `/peer-rpc`, and it
  refuses every other request. The holder answers only an image that one of
  its asset assignments names. The surface still names every image
  `/game-assets/<asset id>` and reads it from its own korrid on
  `/game-assets-object`, so the surface treaty does not change.
- **The cache's location, index and size.** The cache keeps each image at
  `<private state>/game-assets/peer-blobs/<sha256>.<png|jpg|webp>`, the
  naming of `blobs/`. There is no index file: the modification time of a
  blob is the time it was last shown, and each read updates it. A scan when
  korrid opens the cache gives its size, and korrid then keeps the size in
  memory (`PeerArtCache::size_bytes`).
- **How a device notices that a peer's art changed.** By content hash, on
  each list. An asset id is the image's SHA-256, so a changed image has a
  new id. korrid keeps, in memory only, which peers listed which asset id in
  their latest catalog. On a cache miss it reads the image from a reachable
  peer in that list, and the cache checks the bytes against the id before
  it keeps them. A peer with a live connection is asked first. A peer that
  failed to give an image is not asked for it again for a short time.
- **How the cap is set.** A fixed value in the first version:
  `PEER_ART_CACHE_CAP_BYTES`, 512 MiB. There is no setting.
- **How the device's own facts and the peers' facts combine on one card.**
  Fact by fact, as ADR 0067 says. When the device holds the game, each fact
  that its own copy has wins. The single-value facts that a held copy lacks
  (system, cover) come from one peer copy: the first, in the card's order of
  copies, that has any of them. Facts of different peers are not mixed. The
  images are pooled from all peers, only when the device has no image of its
  own. When only peers hold the game, the system and the cover come from the
  copy that the card launches, and the images are pooled from every peer
  copy.

## Considered options

- **Copy all of a peer's art when the devices sync.** Rejected. A device that
  joins would download every image of every peer.
- **Read the art each time, with no cache.** Rejected. The art would be
  missing whenever the peer is offline.
- **Use the art of the holding peer only.** Rejected. When the holding peer
  has no art, the card shows the poster even though another peer has art.
- **Fetch art for every visible game, including peer games.** Rejected. It
  makes duplicate API calls with the person's key.
- **Share play history in this slice.** Moved to its own piece of work. Play
  history is person data, not a content fact.

## Consequences

- A device that only streams, such as a phone, shows art and systems for
  every peer game whose holder has fetched them.
- To list a peer game, korrid asks every peer that holds it. This costs more
  requests than asking one peer.
- A game whose holder has no art plugin or key shows the procedural poster on
  every device.
