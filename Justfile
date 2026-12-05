default:
    @just --list

release-patch publish="":
    @just release patch "{{publish}}"

release-minor publish="":
    @just release minor "{{publish}}"

release-major publish="":
    @just release major "{{publish}}"

# Preview by default. Pass 'push' to commit, tag and push the release.
[positional-arguments]
release version publish="":
    #!/usr/bin/env bash
    set -eu
    case "$2" in
        "") cargo release "$1" ;;
        push) cargo release "$1" --execute --no-confirm ;;
        *) echo "Expected 'push' or no second argument" >&2; exit 2 ;;
    esac
