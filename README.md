# WeTTY Knock

_Sensitive SSH keys knock before use._

WeTTY Knock supports SSH login with a browser-generated key. Open the key icon, create a key, copy its public key into
the target account's `authorized_keys`, then reload the same site in the same browser profile. Sensitive keys prompt on
every login. If no key is available or the server rejects it, OpenSSH can ask for a password.

Set `--ssh-auth=browser-key` with a fixed SSH host and username, one exact HTTPS origin via `--allowed-origin`, and
either `--known-hosts=browser` or an absolute path to a mounted trusted file. This mode uses WebSockets.

### Verifying the SSH server

With `--known-hosts=browser`, compare the fingerprint in the first connection dialog with the server administrator's
copy before choosing **Trust and connect**. The browser saves the public host key for that hostname and port in
IndexedDB. Trust is specific to the browser profile and site. A previously mounted file is not imported.

If the key changes, the dialog shows both fingerprints and blocks login, including password login. Verify the change
independently before typing the complete new fingerprint to replace the saved key. **Cancel** preserves the previous
key. Clearing site data removes both host trust and browser SSH keys.

### Browser agent forwarding

Enable `--browser-agent-forwarding` or `BROWSER_AGENT_FORWARDING=true` to use the generated key from the remote shell.
Forwarding is off by default. The first server must allow agent forwarding. On the destination account, authorize the
same public key. From the WeTTY terminal, list the forwarded key and connect using its RSA SHA-256 algorithm.

```sh
ssh-add -L
ssh -o PubkeyAcceptedAlgorithms=rsa-sha2-256 user@destination
```

Only approve requests you initiated. **Allow once** signs one authentication request. **Allow until disconnected**
appears for ordinary keys when the browser verifies the SSH session proofs and the signature includes the destination
host key. It covers the same key, username and host-key path until disconnect or reload. Sensitive keys always require
individual approval. The remote SSH client still checks the hostname.

### Importing keys

With forwarding enabled, run `ssh-add ~/.ssh/id_ed25519` or `ssh-add ~/.ssh/id_rsa` in the remote terminal. The private
key passes through the WeTTY server in memory before the browser asks for approval. Use this only with a trusted
deployment. Check the fingerprint and select **Import key** to save a non-extractable copy in this browser. The original
file remains on the remote host. Use the key icon to copy the public key, mark it sensitive or remove it.

The browser stores up to eight imported keys (Ed25519 or 2048–8192-bit RSA). Imports with constraints such as
`ssh-add -t`, `-c` or `-h` are rejected. On reconnect, SSH tries the browser-generated key first, followed by imported
keys. Initial login with an imported key always requires **Allow once**, even when forwarding is disabled. A server's
authentication attempt limit may prevent SSH from trying every key or reaching password fallback.

**Upstream project:** [WeTTY](https://github.com/butlerx/wetty), originally created by
[Krishna Srinivas](https://github.com/krishnasrinivas) and maintained by [Cian Butler](https://github.com/butlerx).

## Docker releases

Use `ghcr.io/der-jan/wetty-knock:5.0.0-knock.1` on Linux AMD64. The
[Traefik Compose example](containers/compose.traefik.yaml) uses that image. Set the SSH target and allowed browser
origin for your test server. A TLS deployment needs the HTTPS origin.

Release tags follow `v<upstream-version>-knock.<revision>`. Update `package.json` and `.release-please-manifest.json`,
then push to `rust-v5`. After the Rust preview workflow succeeds, push the matching Git tag on that commit. The release
workflow promotes the tested `sha-<commit>` image to the version without the leading `v`. The rolling `rust-v5-preview`
tag remains available for testing.

The [root Compose example](compose.yaml) includes a demo SSH server and an NGINX proxy. It also exposes WeTTY directly
at `http://localhost:3000/wetty/` for a local test.

See the [migration assessment](docs/rust-migration.md) for the browser SSH port and the
[development guide](docs/development.md) to build from source.

## License

Copyright © 2019 [Cian Butler](https://github.com/butlerx). This project is [MIT](LICENSE) licensed.
