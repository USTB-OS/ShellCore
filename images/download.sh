#!/bin/sh
# Pin both the archive and the raw disk. Never overwrite an existing disk.
set -eu
cd "$(dirname "$0")/.."
action=${1:-download}
arch=${2:-both}
version=$(cat images/VERSION)
base=${IMAGE_BASE_URL:-https://github.com/via-crucis462/ShellCore/releases/download/$version}
case "$arch" in
    rv|la) arches=$arch ;;
    both) arches="rv la" ;;
    *) echo "IMAGE_ARCH must be rv, la or both" >&2; exit 2 ;;
esac
case "$action" in
    download|verify|release) ;;
    *) echo "Expected download, verify or release" >&2; exit 2 ;;
esac

check() {
    expected=$(awk -v name="$2" '$2 == name {print $1}' images/SHA256SUMS)
    test -n "$expected" || { echo "Missing checksum for $2" >&2; exit 1; }
    echo "Checking $2"
    actual=$(sha256sum < "$1")
    if [ "${actual%% *}" != "$expected" ]; then
        echo "SHA-256 mismatch for $2. Check the source and version. Existing files were preserved." >&2
        exit 1
    fi
}

tmp=$(mktemp -d images/.prepare.XXXXXXXX)
trap 'rm -rf "$tmp"' EXIT
for cpu in $arches; do
    file=sdcard-$cpu.img
    case "$cpu" in
        rv) path=${RV_IMAGE:-images/$file}; url=${RV_IMAGE_URL:-$base/$file.xz} ;;
        la) path=${LA_IMAGE:-images/$file}; url=${LA_IMAGE_URL:-$base/$file.xz} ;;
    esac
    if [ "$action" = release ]; then
        check "images/$file.xz" "$file.xz"
        continue
    fi
    if [ -f "$path" ]; then
        check "$path" "$file"
        if [ "$action" = verify ] && [ -f "$path.xz" ]; then
            check "$path.xz" "$file.xz"
        fi
        continue
    fi
    if [ "$action" = verify ]; then
        echo "Missing $path. Run make download-images first." >&2
        exit 1
    fi
    mkdir -p "$(dirname "$path")"
    if [ -f "$path.xz" ]; then
        source=$path.xz
    elif [ -f "$path.gz" ]; then
        source=$path.gz
    else
        echo "Downloading $file ($version)"
        source=$tmp/$file.download
        curl --fail --silent --show-error --location --retry 3 --connect-timeout 20 \
            --proto '=https' --proto-redir '=https' "$url" -o "$source" || {
            echo "Check Release $version or configure RV_IMAGE_URL and LA_IMAGE_URL." >&2
            exit 1
        }
    fi
    magic=$(od -An -tx1 -N6 "$source" | tr -d ' \n')
    case "$magic" in
        fd377a585a00)
            check "$source" "$file.xz"
            xz -dc "$source" > "$tmp/$file"
            ;;
        1f8b*) gzip -dc "$source" > "$tmp/$file" ;;
        *) cp "$source" "$tmp/$file" ;;
    esac
    check "$tmp/$file" "$file"
    if [ "$source" = "$tmp/$file.download" ] && [ "$magic" = fd377a585a00 ]; then
        mv -n "$source" "$path.xz"
    fi
    mv -n "$tmp/$file" "$path"
done

if [ "$action" = release ]; then
    test "$arch" = both || { echo "Release requires both architectures" >&2; exit 2; }
    command -v gh >/dev/null || { echo "Install GitHub CLI and run gh auth login." >&2; exit 1; }
    gh release create "$version" images/sdcard-rv.img.xz images/sdcard-la.img.xz images/SHA256SUMS \
        --target "$(git rev-parse HEAD)" --title "$version" --latest=false \
        --notes "ShellCore preliminary test disks (RISC-V and LoongArch). Verify with SHA256SUMS."
fi
