#!/usr/bin/env bash
# Works out what the review of a milestone release pull request (milestone/<version> into
# main) still has to read, and prints it as Markdown for the reviewer.
#
# A release pull request moves hundreds of files, but nearly all of it was reviewed already in
# the pull requests that landed on the milestone branch. Reading it all again costs a full
# review's worth of turns many times over and finds nothing new. What can still hide in it:
#   - a pull request merged without an approval on its last commit (pushed after the review),
#   - commits pushed straight to the milestone branch, without a pull request,
#   - conflict resolutions in merges of main into the milestone branch.
# This script lists exactly those, with the git command that shows each part.
#
# Usage: release-review-scope.sh <base-ref> <head-ref> <owner/repo>
# Needs git history of both refs and `gh` with read access to pull requests.
set -euo pipefail

base=$1
head=$2
repo=$3

# The review bot posts as claude[bot] (until 2026-12-15) or github-actions[bot]; an approval by
# anyone with write access counts too.
approved_reviews() {
  gh api --paginate "repos/$repo/pulls/$1/reviews" \
    --jq '.[] | select(.state == "APPROVED") | "\(.commit_id) \(.user.login)"'
}

last_review_by_bot() {
  gh api --paginate "repos/$repo/pulls/$1/reviews" \
    --jq '.[] | select(.user.login == "claude[bot]" or .user.login == "github-actions[bot]") | .commit_id' | tail -n 1
}

reviewed=()
partly=()
direct=()
merges=()
findings=()

while read -r sha subject; do
  parents=$(git rev-list --parents -n 1 "$sha" | wc -w)
  if [[ $subject =~ ^Merge\ pull\ request\ \#([0-9]+)\ from\ ([^ ]+) ]]; then
    pr=${BASH_REMATCH[1]}
    branch=${BASH_REMATCH[2]#*/}
    pr_head=$(git rev-parse "$sha^2")
    if [[ $branch == chore/sync-main-into-milestone* ]]; then
      # Main's code was reviewed on main; only the resolution of conflicts is new.
      while read -r inner; do
        merges+=("$inner (from #$pr, a sync of main)")
      done < <(git rev-list --merges "$sha^1..$pr_head")
      continue
    fi
    if approved_reviews "$pr" | awk '{print $1}' | grep -qx "$pr_head"; then
      reviewed+=("#$pr")
      continue
    fi
    since=$(approved_reviews "$pr" | tail -n 1 | awk '{print $1}')
    note="approved on an earlier commit"
    if [[ -z $since ]]; then
      since=$(last_review_by_bot "$pr")
      note="reviewed with findings and never approved; check that every finding was fixed"
    fi
    if [[ $since == "$pr_head" ]]; then
      partly+=("#$pr: its last commit was reviewed with findings and merged without an approval. Check each finding listed under \"Findings left open\" against the merged code.")
      findings+=("$pr")
    elif [[ -n $since ]] && git cat-file -e "$since^{commit}" 2>/dev/null; then
      partly+=("#$pr: $note. Read \`git diff $since $pr_head\`.")
    else
      partly+=("#$pr: no review found. Read the whole pull request: \`git diff $sha^1...$pr_head\`.")
    fi
  elif ((parents > 2)); then
    merges+=("$sha ($subject)")
  else
    direct+=("$sha $subject")
  fi
done < <(git log --first-parent --format='%H %s' "$base..$head")

print_list() {
  local item
  if (($# == 0)); then
    echo "- none"
    return
  fi
  for item in "$@"; do
    echo "- $item"
  done
}

echo "## Pull requests approved on their last commit (already reviewed, do not read again)"
print_list "${reviewed[@]}"
echo
echo "## Pull requests with unreviewed commits (read the given diff in full)"
print_list "${partly[@]}"
echo
echo "## Commits pushed without a pull request (read each with \`git show <sha>\`)"
print_list "${direct[@]}"
echo
echo "## Merges (read each conflict resolution with \`git show --remerge-diff <sha>\`)"
print_list "${merges[@]}"

if ((${#findings[@]} > 0)); then
  echo
  echo "## Findings left open (the review bot's comments on the last commit of each pull request)"
  for pr in "${findings[@]}"; do
    pr_head=$(gh api "repos/$repo/pulls/$pr" --jq .head.sha)
    echo
    echo "### #$pr"
    gh api --paginate "repos/$repo/pulls/$pr/comments" \
      --jq ".[] | select((.user.login == \"claude[bot]\" or .user.login == \"github-actions[bot]\") and .original_commit_id == \"$pr_head\") | \"- \\(.path):\\(.original_line // .line): \\(.body | split(\"\\n\")[0])\""
    gh api --paginate "repos/$repo/issues/$pr/comments" \
      --jq '[.[] | select(.user.login == "claude[bot]" or .user.login == "github-actions[bot]")] | last | .body // empty'
  done
fi
