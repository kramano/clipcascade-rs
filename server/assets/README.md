# Browser login assets

`login.js` adapts the login form to ClipCascade's SHA3-512 hexadecimal password
wire representation. It calls the bundled library; it does not implement SHA3.

`sha3.min.js` is an unchanged vendored copy of **js-sha3 0.8.0**, by Chen,
Yi-Cyuan (emn178), licensed under MIT. It is byte-for-byte identical to the
file in the pinned Java reference:

`reference/java/upstream/ClipCascade_Server/ClipCascade_Backend/src/main/resources/static/assets/js/sha3.min.js`

Reference commit: `2f027d88b2a6b4f77d2b100840072df17343d3d8`.
Original project: [emn178/js-sha3 v0.8.0](https://github.com/emn178/js-sha3/tree/v0.8.0).
The original copyright header is preserved. The accompanying license is in
`js-sha3.LICENSE`.
