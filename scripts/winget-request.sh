#!/bin/bash
# Puts the winget files on a branch of Ascend's fork of winget-pkgs, and prints the link that opens the request.
#   scripts/winget-request.sh <folder with the files> <version> <fork to read> <fork to push to>
# The fork has hundreds of thousands of files, so only the folders on the way to ours are read.
set -euo pipefail
files=$(realpath "$1") version=$2 from=$3 to=$4
name=RMoura98.Niwcast
branch=$name-$version
work=$(mktemp -d)
trap 'rm -rf "$work"' EXIT
git clone --quiet --bare --depth 1 --filter=tree:0 --branch master "$from" "$work"
export GIT_DIR=$work
export GIT_AUTHOR_NAME=RMoura98 GIT_AUTHOR_EMAIL=27810563+RMoura98@users.noreply.github.com
export GIT_COMMITTER_NAME=$GIT_AUTHOR_NAME GIT_COMMITTER_EMAIL=$GIT_AUTHOR_EMAIL

# put <tree, or nothing> <folder> <new tree>: the tree with that folder in it.
put() {
  { [ -z "$1" ] || git ls-tree "$1" | awk -F'\t' -v name="$2" '$2 != name'; printf '040000 tree %s\t%s\n' "$3" "$2"; } | git mktree --missing
}
new=$(for file in "$files"/*.yaml; do printf '100644 blob %s\t%s\n' "$(git hash-object -w "$file")" "$(basename "$file")"; done | git mktree)
path=(manifests r RMoura98 Niwcast "$version")
for ((i = ${#path[@]} - 1; i >= 0; i--)); do
  above=$(IFS=/; echo "${path[*]:0:i}")
  new=$(put "$(git rev-parse --quiet --verify "master:$above" || true)" "${path[i]}" "$new")
done
commit=$(git commit-tree "$new" -p master -m "New version: $name version $version")
git push --quiet --force "$to" "$commit:refs/heads/$branch"

encode() { jq -rn --arg text "$1" '$text | @uri'; }
body="## Description

New version: $name version $version. I'm the maintainer of the project.

## Checklist

- [x] Signed the [Contributor License Agreement](https://cla.opensource.microsoft.com)
- [x] This PR only modifies one (1) manifest
- [x] Validated manifest with \`winget validate --manifest <path>\`
- [x] Tested manifest with \`winget install --manifest <path>\`
- [x] Manifest conforms to the [1.28 schema](https://github.com/microsoft/winget-pkgs/tree/master/doc/manifest/schema/1.28.0)"
echo "https://github.com/microsoft/winget-pkgs/compare/master...RMoura98:winget-pkgs:$branch?expand=1&title=$(encode "New version: $name version $version")&body=$(encode "$body")"
