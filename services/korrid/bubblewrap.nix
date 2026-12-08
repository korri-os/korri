# ADR 0015: the bubblewrap that korrid names at build time (KORRID_BWRAP).
#
# bubblewrap 0.12.0 opens every folder above a bind's target for reading, and
# the game user may only pass through /var/lib/korri (issue #660). Upstream
# fixed this in 0.13.1 with commit c336e929 ("Use O_PATH when opening parent
# directories", containers/bubblewrap#806); this applies that commit,
# unchanged, until nixpkgs carries 0.13.1. Drop the patch then.
{ bubblewrap }:
bubblewrap.overrideAttrs (old: {
  patches = (old.patches or [ ]) ++ [ ./patches/bubblewrap-o-path-parents.patch ];
})
