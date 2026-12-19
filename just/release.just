# Pinout release & branch management recipes.

set working-directory := '..'

[private]
default:
    @just --list release

# Safely merge develop into master and push
merge:
    #!/usr/bin/env bash
    set -euo pipefail

    echo "==> Checking git working directory..."
    if ! git diff-index --quiet HEAD --; then
        echo "❌ Error: You have uncommitted changes. Please commit or stash them before merging."
        exit 1
    fi

    echo "==> Running tests before merge..."
    cargo test --quiet

    echo "==> Fetching latest changes from GitHub..."
    git fetch origin

    echo "==> Switching to master..."
    git checkout master
    git pull --rebase origin master

    echo "==> Merging develop into master..."
    git merge develop -m "Merge branch 'develop' into master"

    echo "==> Pushing master to GitHub..."
    git push origin master

    echo "==> Switching back to develop..."
    git checkout develop

    echo ""
    echo "✅ Successfully merged develop into master and pushed to GitHub!"

# Create, tag, and push a new release (e.g.: just release create 0.2.0)
create version:
    #!/usr/bin/env bash
    set -euo pipefail

    version="{{version}}"
    version="${version#v}"
    echo "==> Preparing release v${version}..."

    if ! git diff-index --quiet HEAD --; then
        echo "❌ Error: Working tree has uncommitted changes. Please commit or stash them first."
        exit 1
    fi

    current_branch=$(git rev-parse --abbrev-ref HEAD)
    if [ "$current_branch" = "develop" ]; then
        echo "==> Merging develop to master first..."
        just release merge
        git checkout master
    elif [ "$current_branch" != "master" ]; then
        echo "❌ Error: Releases must be triggered from 'develop' or 'master' branch (currently on '$current_branch')."
        exit 1
    fi

    echo "==> Running test suite..."
    cargo test --quiet

    echo "==> Updating version to ${version} in Cargo.toml..."
    sed -i -E "s/^version = \"[^\"]*\"/version = \"${version}\"/" Cargo.toml
    cargo check --quiet

    today=$(date +%Y-%m-%d)
    metainfo="flatpak/io.github.irelandqlan.Pinout.metainfo.xml"
    if [ -f "$metainfo" ] && grep -q "<releases>" "$metainfo" && ! grep -q "version=\"${version}\"" "$metainfo"; then
        sed -i -E "s|<releases>|<releases>\n    <release version=\"${version}\" date=\"$today\" />|" "$metainfo"
    fi

    echo "==> Committing release bump..."
    git commit -am "chore: bump version to ${version}"

    echo "==> Creating git tag v${version}..."
    git tag -a "v${version}" -m "Release v${version}"

    echo "==> Pushing commit and tag to GitHub..."
    git push origin master
    git push origin "v${version}"

    if [ "$current_branch" = "develop" ]; then
        echo "==> Updating develop with the release commit..."
        git checkout develop
        git merge master --ff-only || git merge master -m "Merge master into develop after v${version}"
        git push origin develop
    fi

    echo ""
    echo "🎉 Release v${version} published!"
    echo "GitHub Actions is now compiling the Flatpak release bundle."
