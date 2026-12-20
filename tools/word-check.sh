#!/bin/sh
# Development only: opens DOCX files in Microsoft Word on macOS and saves
# each as PDF, then turns the pages into pictures. A file Word has to repair
# makes Word show a dialog, and the script reports a timeout for it.
#
#   tools/word-check.sh outdir file.docx [more.docx ...]
#
# Word is sandboxed and may only read folders it was given access to, so the
# files are copied into Word's own container first. This version of Word
# does not answer the "close" command, so Word is quit at the end, but only
# if every document it has open is one of ours.
set -eu
outdir=$1
shift
mkdir -p "$outdir"
box="$HOME/Library/Group Containers/UBF8T346G9.Office/hieratic-check"
mkdir -p "$box"
status=0
for docx in "$@"; do
    name=$(basename "$docx" .docx)
    cp "$docx" "$box/$name.docx"
    rm -f "$box/$name.pdf" "$outdir/$name.pdf" "$outdir/$name"-*.png
    if osascript - "$box/$name.docx" "$box/$name.pdf" <<'OSA' >/dev/null 2>"$box/$name.err"
on run argv
    set src to item 1 of argv
    set dst to item 2 of argv
    with timeout of 90 seconds
        tell application "Microsoft Word"
            launch
            set nBefore to count of documents
            open file name src
            if (count of documents) is nBefore then error "Word did not open the file"
            -- Never a document of somebody else that came to the front.
            if (full name of active document as text) does not contain "hieratic-check" then error "another document came to the front"
            save as active document file name dst file format format PDF
        end tell
    end timeout
end run
OSA
    then
        if [ -s "$box/$name.pdf" ]; then
            cp "$box/$name.pdf" "$outdir/$name.pdf"
            pages=$(swift "$(dirname "$0")/pdf2png.swift" "$outdir/$name.pdf" "$outdir" 2>/dev/null || echo "? pages")
            echo "ok       $docx -> $outdir/$name.pdf ($pages)"
        else
            echo "no pdf   $docx"
            status=1
        fi
    else
        echo "FAILED   $docx: $(cat "$box/$name.err")"
        status=1
    fi
done
# Quit Word if nothing but our copies is open.
osascript - "$box" <<'OSA' 2>/dev/null || echo "note: Word left running"
on run argv
    set box to item 1 of argv
    tell application "Microsoft Word"
        set ours to true
        -- By number: the list of all documents is not always given.
        repeat with i from 1 to (count of documents)
            if (full name of document i as text) does not contain "hieratic-check" then set ours to false
        end repeat
        if ours then
            quit saving no
        else
            error "other documents are open"
        end if
    end tell
end run
OSA
sleep 2
rm -rf "$box"
exit $status
