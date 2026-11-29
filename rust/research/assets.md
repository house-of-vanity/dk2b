# Dota image source and boundaries

GSI gives entity names. Artwork is fetched separately from public Valve CDN:
`https://cdn.cloudflare.steamstatic.com/apps/dota2/images/dota_react/{heroes|abilities|items}/{name}.png`.

Primary implementation sources:
- [Dota2GSI](https://github.com/antonpup/Dota2GSI): entity names and game-state shape.
- [OpenDota constants hero paths](https://github.com/odota/dotaconstants/blob/master/build/heroes.json): corresponding public Valve image paths.

Verified actual hero, ability and item downloads on Windows, 2026-11-28:
crystal_maiden, crystal_maiden_crystal_nova, blink, tranquil_boots.
Public CDN availability is not guaranteed; the UI has fallback labels.

The daemon owns fetches and disk cache; UI workers communicate with authenticated
loopback HTTP on the existing port. No read of Dota's process memory or files is
needed for these images. The GSI/socket token is not forwarded to the CDN.
Names are allowlisted, redirects disabled, downloads limited to 2 MiB and image
dimensions checked before decoding. Cache writes use temporary files/rename;
write failure still returns a downloaded image. Storage and image concurrency
are independent. This does not imply Valve endorsement of the application.
