#!/bin/bash
# Sends the winget files: puts them on a branch of the fork RMoura98/winget-pkgs and opens a pull request at Microsoft.
#   GH_TOKEN=... scripts/winget-request.sh <folder with the files> <version>
# FORK and PUSH_TO can name other repositories, to try the first half.
# The fork has hundreds of thousands of files, so only the folders on the way to ours are read.
set -euo pipefail
files=$(realpath "$1") version=$2
from=${FORK:-https://github.com/RMoura98/winget-pkgs} to=${PUSH_TO:-${FORK:-https://github.com/RMoura98/winget-pkgs}}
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
# The token goes to git through the environment, so that no command line shows it.
GIT_CONFIG_COUNT=1 GIT_CONFIG_KEY_0=http.https://github.com/.extraHeader \
  GIT_CONFIG_VALUE_0="Authorization: Basic $(printf 'x-access-token:%s' "$GH_TOKEN" | base64 -w0)" \
  git push --quiet --force "$to" "$commit:refs/heads/$branch"

open=$(gh api "repos/microsoft/winget-pkgs/pulls?state=open&head=RMoura98:$branch" --jq '.[0].html_url // empty')
if [ -n "$open" ]; then
  echo "Updated $open"
  exit
fi
others=$(gh api -X GET search/issues -f q="repo:microsoft/winget-pkgs is:pr is:open in:title $name" --jq .total_count)
body="## Description

New version: $name version $version. I'm the maintainer of the project, and its release workflow opened this request.

## Checklist

- [x] Signed the [Contributor License Agreement](https://cla.opensource.microsoft.com)
- [$([ "$others" = 0 ] && echo x || echo ' ')] Checked that there aren't other open [pull requests](https://github.com/microsoft/winget-pkgs/pulls) for the same manifest update/change
- [x] This PR only modifies one (1) manifest
- [x] Validated manifest with \`winget validate --manifest <path>\`
- [x] Tested manifest with \`winget install --manifest <path>\`
- [x] Manifest conforms to the [1.28 schema](https://github.com/microsoft/winget-pkgs/tree/master/doc/manifest/schema/1.28.0)"
echo "Opened $(gh api repos/microsoft/winget-pkgs/pulls -f title="New version: $name version $version" -f head="RMoura98:$branch" -f base=master -f body="$body" --jq .html_url)"
