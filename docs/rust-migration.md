# Porting WeTTY Knock to the Rust server

The current sync stops at upstream commit [`7d594ab`][typescript], the last revision before the [Rust server
merge][rust]. It uses upstream's [TypeScript `env` fix][env], which also supports uutils. The Rust server already has
its own equivalent detector, PTY lifecycle, and terminal flow control.

## How much moves to Rust?

Roughly **900 lines of existing TypeScript server code** are the starting point for the Rust port, plus changes around
the new server's protocol, configuration, and session lifecycle. The count covers the current production code in
`src/server/browserAgent/`. The Rust implementation will also need integration points and tests.

| Area                                                       | Current size | Work for a Rust-based fork                                                                                                                                                                                       |
| ---------------------------------------------------------- | -----------: | ---------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------- |
| Browser SSH and key management in `src/client/wetty/auth/` | ~1,640 lines | Keep key generation, IndexedDB, WebCrypto signing, host trust, key management, and approval UI in TypeScript. Reconnect those modules to the new transport and page bootstrap.                                   |
| Server SSH integration in `src/server/browserAgent/`       |   ~920 lines | Port the OpenSSH agent socket, login and forwarding mediation, host-key callback, import handling, request cancellation, and cleanup. Integrate with Rust's existing SSH command planning and session lifecycle. |
| Shared browser SSH protocol in `src/protocol/`             |   ~480 lines | Keep the browser codecs. Implement the corresponding Rust message types and validation for the fields and SSH payloads the server handles.                                                                       |

Counts exclude tests and generic terminal protocol code. The key manager's toolbar and styles are outside these counts.
The browser remains the persistent key store and performs signing. The server relays approved imports and keeps the
transient request state tied to one browser connection.

## Integration points

1. **Browser transport.** The TypeScript fork uses Socket.IO events for browser SSH. Upstream now sends terminal data in
   binary WebSocket frames and control messages as JSON. It also offers a terminal fallback over SSE and POST. Add typed
   browser SSH messages to the WebSocket path and extend the shared protocol fixtures. Account for signature,
   host-proof, and key-import payloads when choosing message-specific limits. Keep browser-key mode and private-key
   import on the WebSocket path.
2. **Session and OpenSSH.** Add a browser-key mode at the Rust session's command-planning and spawn boundary. Set up
   separate login and forwarding sockets, the host-key callback, and the browser request handlers before spawning
   OpenSSH. Tie their lifetimes to the connection and cancel pending approval requests when the browser disconnects or
   the terminal closes. Preserve host verification and password or keyboard-interactive fallback.
3. **Configuration and page bootstrap.** Carry the existing browser-key, forwarding, origin, and host-trust settings
   across the Node-to-Rust configuration boundary. Pass the browser SSH settings through the Rust-rendered page. Keep
   exact-origin enforcement for browser-key sessions and preserve the browser's existing storage scope and schema.
4. **Regression coverage.** Adapt the real OpenSSH integration suite to the Rust backend and the new transport. Cover
   initial login, first-use and changed host keys, forwarded signatures, imports, disconnect cancellation, and the
   sensitive-key rule that every use needs a fresh approval. Include the verified host-bound session grant for ordinary
   keys.

A first milestone is browser-key login with browser-managed host verification over the new WebSocket transport.
Forwarding, imports, and session grants can follow in separate changes. Feature parity requires each of those paths,
including the sensitive-key approval policy.

[typescript]: https://github.com/butlerx/wetty/commit/7d594ab
[rust]: https://github.com/butlerx/wetty/pull/760
[env]: https://github.com/butlerx/wetty/pull/746
