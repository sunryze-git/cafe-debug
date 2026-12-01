#!/usr/bin/env bash
# Check that a release milestone is ready to cut and list what it ships.
set -euo pipefail

version=${1:?usage: release-check.sh X.Y.Z}
status=0

prs=$(gh pr list --state all --limit 500 --json number,title,state,mergedAt,milestone)
last_tag=$(git describe --tags --abbrev=0 --match 'v*')
since=$(date -u -d "$(git log -1 --format=%cI "$last_tag")" +%Y-%m-%dT%H:%M:%SZ)

echo "Open in milestone $version:"
open=$(
  jq -r --arg v "$version" '.[]|select(.state=="OPEN" and .milestone.title==$v)|"#\(.number) \(.title)"' <<<"$prs"
  gh issue list --state open --milestone "$version" --json number,title --jq '.[]|"#\(.number) \(.title)"'
)
if [ -n "$open" ]; then
  echo "$open"
  status=1
else
  echo "  none"
fi

echo "Merged since $last_tag without a milestone:"
unassigned=$(jq -r --arg t "$since" '.[]|select(.state=="MERGED" and .mergedAt>$t and .milestone==null)|"#\(.number) \(.title)"' <<<"$prs")
if [ -n "$unassigned" ]; then
  echo "$unassigned"
  status=1
else
  echo "  none"
fi

echo "Merged in $version:"
jq -r --arg v "$version" '.[]|select(.state=="MERGED" and .milestone.title==$v)|"  #\(.number) \(.title)"' <<<"$prs"

exit "$status"
