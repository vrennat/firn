# Firn release notices

## What to publish

Tanner controls both addresses. Keep them stable across repository moves.
Publish the release and the download page first. Check both before replacing
the notice. The following example is a format sample, not release notes.

1. Serve a permanent HTML page at `https://firn.vrennat.com/download/` with
   the release number, full notes, links to the Mac and Windows packages,
   checksums and manual install instructions. Say which builds are signed.
   The page must wait for a click before downloading anything.
2. Serve `https://firn.vrennat.com/updates/v1.txt` directly over HTTPS with
   HTTP/2, status 200, `Content-Type: text/plain` (or
   `text/plain; charset=utf-8`). No redirect, content encoding, range or
   trailers. If supplied, Content-Length must be the exact decimal byte count.
   Keep response headers below 4 KiB. Allow revalidation on the next launch.
   Keep both paths out of the web game's fallback route.
3. Write exactly two ASCII lines, each ending in LF, at most 128 bytes total.

```text
0.1.2
New lifts on Alderhorn and smoother landings.
```

Use three decimal numbers from 0 to 999, with no leading zeros or suffix.
Use the version in Cargo.toml of the newest public release that is available
on both platforms. Keep the second line to 92 characters. Use letters,
digits, spaces, periods, commas, straight apostrophes, exclamation marks and
hyphens. Include a letter. No leading or trailing space. Use plain game news
without links or instructions. Someone who can edit the file can change the
words players see.

## How to enable it

After publication and review, set `FIRN_UPDATES=1` in the build environment
of the desktop release with the default features. Leave it unset for private
builds. The value is a switch, never a URL. Browser builds, smoke tests
and direct Afterglow launches skip the check. Tests use local replies.

Settings → Interface → Check for updates starts on. Turning it off clears the
notice and stops pending work. Turning it back on takes effect next launch.
Firn makes one background GET, with no cookies, identity, version, platform,
player data or request body. The service still sees the connection's source
IP. Keep request logs and analytics off. After five seconds, on failure, or
when skiing starts, Firn stops waiting. Only a newer release appears, on
the title screen. Opening the page requires confirmation. Firn never fetches
a package or changes the installation.
