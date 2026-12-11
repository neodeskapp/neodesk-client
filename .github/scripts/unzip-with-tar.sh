#!/usr/bin/env bash
# unzip for a Windows runner whose Git Bash has none: unpacks with Windows'
# own tar, which reads zip files. Takes what the Flutter action calls,
#   unzip [-q] [-o] <archive> -d <directory>
# and nothing else.
set -euo pipefail

archive=""
dest="."
while [ $# -gt 0 ]; do
  case "$1" in
    -q | -o | -qo | -oq) ;;
    -d)
      shift
      dest="${1:?-d needs a directory}"
      ;;
    -*)
      echo "unzip-with-tar: option $1 is not supported" >&2
      exit 2
      ;;
    *)
      [ -z "$archive" ] || { echo "unzip-with-tar: one archive, no file list" >&2; exit 2; }
      archive="$1"
      ;;
  esac
  shift
done
[ -n "$archive" ] || { echo "unzip-with-tar: no archive" >&2; exit 2; }

mkdir -p "$dest"
"${SYSTEMROOT:-C:\\Windows}\\System32\\tar.exe" -xf "$(cygpath -w "$archive")" -C "$(cygpath -w "$dest")"
