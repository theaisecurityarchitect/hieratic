#!/bin/sh
# Development only: writes the examples, has Microsoft Word on macOS turn
# them into pages, and compares these with the pictures kept in
# tools/pages. What differs is named, and shown in pictures in outdir.
#
#   tools/picture-check.sh outdir [name ...]          compare
#   tools/picture-check.sh --keep outdir [name ...]   take the pages as they are now
#
# Without names all examples are taken. Another version of Word or other
# fonts can move lines: look at the differences before keeping new pictures.
# It needs the program: cargo build.
set -eu
keep=
if [ "${1:-}" = "--keep" ]; then
    keep=--keep
    shift
fi
[ $# -ge 1 ] || { echo "usage: picture-check.sh [--keep] outdir [name ...]" >&2; exit 2; }
mkdir -p "$1"
outdir=$(cd "$1" && pwd)
shift
tools=$(cd "$(dirname "$0")" && pwd)
root=$(dirname "$tools")
examples=$root/examples
mkdir -p "$outdir/docx" "$outdir/pdf" "$outdir/different" "$tools/pages"
rm -f "$outdir"/docx/*.docx "$outdir"/pdf/*.pdf "$outdir"/different/*.png

write() { # name input [options]
    name=$1 input=$2
    shift 2
    "$root/target/debug/hieratic" render "$input" -o "$outdir/docx/$name.docx" "$@" >/dev/null
}

if [ $# -eq 0 ]; then
    set -- $(cd "$examples" && ls *.json | sed 's/\.json$//') \
        $(cd "$examples/templates" && ls *-data.json | sed 's/^/template-/; s/-data\.json$//')
fi
for name in "$@"; do
    case $name in
    template-*)
        of=${name#template-}
        write "$name" "$examples/templates/$of.json" --data "$examples/templates/$of-data.json"
        ;;
    *)
        before=
        case $name in
        offer) before=letterhead ;;
        confirmation) before=confirmation-form ;;
        esac
        files=
        for asset in "$examples"/assets/*; do files="$files --file assets/$(basename "$asset")"; done
        (
            cd "$examples"
            if [ -n "$before" ]; then
                made=$outdir/docx/$before.docx
                [ -f "$made" ] || "$root/target/debug/hieratic" render "$before.json" -o "$made" $files >/dev/null
                write "$name" "$name.json" $files --file "$made"
            else
                # Today's date would differ every day.
                sed -E 's/\{[^{}]*"name": "date"[^{}]*\}/"19 December 2026"/g' "$name.json" > "$outdir/$name.json"
                write "$name" "$outdir/$name.json" $files
            fi
        )
        ;;
    esac
done

status=0
for name in "$@"; do
    set -- "$@" "$outdir/docx/$name.docx"
    shift
done
sh "$tools/word-check.sh" "$outdir/pdf" "$@" || status=1
for docx in "$@"; do
    set -- "$@" "$outdir/pdf/$(basename "$docx" .docx).pdf"
    shift
done
[ $status -eq 0 ] || { echo "Word did not take every file" >&2; exit 1; }
swift "$tools/compare-pages.swift" $keep "$tools/pages" "$outdir/different" "$@"
