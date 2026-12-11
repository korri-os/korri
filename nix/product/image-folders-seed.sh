# korri-plugin-folder-seed ROOT NAME=TREE... (ADR 0117, image folders)
#
# For each image folder whose ROOT/NAME is absent, copy TREE there and root
# each program of its programs.json under ROOT/NAME/roots, as
# korri-plugin-dev --install does. A folder that is there, the image's or a
# newer one the person installed, is never touched.
root=$1
shift
install -d -m 0755 "$root"
for pair in "$@"; do
  name=${pair%%=*}
  tree=${pair#*=}
  dir="$root/$name"
  if [[ -e "$dir" || -L "$dir" ]]; then
    echo "keep $dir"
    continue
  fi
  work="$root/.seed-$name"
  rm -rf "$work"
  install -d -m 0755 "$work" "$work/roots" "$work/roots.previous"
  cp -R "$tree/plugin" "$work/plugin"
  chmod -R u+w,go-w "$work/plugin"
  for file in namespace programs.json programs.previous.json; do
    install -m 0644 "$tree/$file" "$work/$file"
  done
  mv "$work" "$dir"
  # Roots last, at their final path: the system generation keeps the builds
  # until then.
  while IFS=$'\t' read -r program path; do
    nix-store --realise --add-root "$dir/roots/$program" "$path" >/dev/null
  done < <(jq -r 'to_entries[] | [.key, .value.nix] | @tsv' "$dir/programs.json")
  echo "seeded $dir"
done
