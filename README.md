# WeTTY Knock

_Sensitive SSH keys knock before use._

The `rust-v5` branch is the WeTTY Knock migration to upstream WeTTY 5.0.0. The preview supports upstream terminal and
SSH access. The SSH key manager can create, copy, flag, and remove browser keys. Browser-key login and per-use approvals
are pending.

**Upstream project:** [WeTTY](https://github.com/butlerx/wetty), originally created by
[Krishna Srinivas](https://github.com/krishnasrinivas) and maintained by [Cian Butler](https://github.com/butlerx).

## Testing the Rust preview

Use `ghcr.io/der-jan/wetty-knock:rust-v5-preview` on a Linux AMD64 test server. The
[Traefik Compose example](containers/compose.traefik.yaml) uses that image. Set the SSH target and allowed browser
origin for your test server. A TLS deployment needs the HTTPS origin.

The [root Compose example](compose.yaml) includes a demo SSH server and an NGINX proxy. It also exposes WeTTY directly
at `http://localhost:3000/wetty/` for a local test.

See the [migration assessment](docs/rust-migration.md) for the browser SSH port and the
[development guide](docs/development.md) to build from source.

## License

Copyright © 2019 [Cian Butler](https://github.com/butlerx). This project is [MIT](LICENSE) licensed.
