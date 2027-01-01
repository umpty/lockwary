#!/bin/bash
# usage: fetch.sh DIRECTORY OWNER/NAME LOCKFILE [COUNT]
# Clones the history of a public repository without file contents and fetches
# the last COUNT versions of one lock file.
set -u
directory=$1
repo=$2
lock=$3
count=${4:-25}
name=${repo//\//__}
slug=${lock//\//_}
mkdir -p "$directory"
if [ ! -f "$directory/$name/HEAD" ]; then
  timeout 900 git clone -q --bare --filter=blob:none --no-tags "https://github.com/$repo.git" "$directory/$name" || { echo "clone failed: $repo"; exit 0; }
fi
cd "$directory/$name" || exit 0
git log --first-parent --format=%H -n $((count + 1)) -- "$lock" > "$directory/$name@$slug.commits"
while read -r commit; do
  blob=$(git rev-parse -q --verify "$commit:$lock") || continue
  git cat-file -e "$blob" 2>/dev/null < /dev/null || echo "missing: $commit"
  for manifest in package.json composer.json pyproject.toml Cargo.toml; do
    git cat-file -e "$commit:$manifest" 2>/dev/null < /dev/null
  done
  case "$lock" in
    Cargo.lock)
      git ls-tree -r --name-only "$commit" | grep -E '(^|/)Cargo\.toml$' | while read -r member; do
        git cat-file -e "$commit:$member" 2>/dev/null < /dev/null
      done
      ;;
  esac
done < "$directory/$name@$slug.commits"
echo "$repo: $(wc -l < "$directory/$name@$slug.commits") commits"
