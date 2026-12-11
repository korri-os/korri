# ADR 0043; approved schema sheet row 13. Pin the actual published bytes,
# not the moving Pages catalog or a list of builder outputs.
{
  catalogUrl = "https://github.com/korri-os/plugins/releases/download/build-c762bd22b60b-modifier-ids/catalog.json";
  catalogSha256 = "sha256-0B+1xT69PjVIFI31OLyME4SCv82VzPk+VR5sNmZp8E0=";
  # ADR 0117: this catalog's @korri:pico8 release carries `hosts`, which the
  # host refuses; pico8 ships as a plugin folder (image-folders.nix). No
  # image, import or acceptance check reads these records.
  refused = [ "korri-plugin-pico8" ];
}
