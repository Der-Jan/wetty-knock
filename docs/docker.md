# Dockerized Version

WeTTY can be run from a container to ssh to a remote host or the host system. This is handy for quick deployments. Just
modify `compose.yaml` for your host and run:

```sh
$ docker compose up -d
```

This will start 2 containers, one will be WeTTY container running ssh client the other will be a container running ssh
server.

Visit <http://localhost:3000/wetty/> in your browser, or <http://wetty.com/wetty/> through the nginx container once
`wetty.com` resolves to your machine.

The default username is `term` and the password is `term`, if you did not modify `SSHHOST`

In the docker version all flags can be accessed as environment variables such as `SSHHOST` or `SSHPORT`.

If you don't want to build the image yourself, remove the `build:` block.

If you wish to use the WeTTY container in prod just modify the WeTTY container to have `SSHHOST` point to the server you
want to ssh to and remove the ssh server container.

## Test clipboard images in the container

For an isolated test instance built from this branch, set `WETTY_CLIPBOARD_TEST=1` in the container environment and
connect over WebSocket. The probe is off by default. Keep the instance access-controlled. A client can upload as soon
as its WebSocket opens, before SSH authentication. Use a private, size-limited tmpfs for `/tmp`.

Focus the terminal and use the browser's regular Paste command with a screenshot. On macOS, use Cmd+V.
The confirmation shows the container path and byte count. Check the file while the tab is still connected:

```sh
docker compose exec wetty sh -c 'ls -l /tmp/wetty-clipboard-*'
```

The probe accepts one PNG or JPEG per paste, up to 5 MiB. It checks the file signature without decoding the image.
Up to four sessions can hold images at once. Each successful paste replaces that session's previous image.
Closing the WebSocket removes its file. The probe sends neither the image nor its path to the SSH host.

## Paste images using a shared host directory

Use this mode when the SSH user sees the Docker host's filesystem at the same absolute path.
It requires a WeTTY build containing this feature and a WebSocket connection. Set one variable
in the Compose project's `.env` file, for example:

```dotenv
WETTY_UPLOAD_HOST_PATH=/home/alice/.cache/wetty/uploads
```

Include `containers/compose.uploads.yaml` as a Compose override. It binds that directory to
`/uploads` and passes the host path to WeTTY. Create the directory first. If your SSH server
is another container, also mount the directory there at the **host path**.

Keep the directory private and restrict access to WeTTY before the WebSocket opens.
Uploads are available before SSH login. The container needs write access, and the SSH user
needs read access. For different UIDs, use a dedicated shared group, set the directory's
group and mode to that group and `2770`, and add its numeric GID to the WeTTY service's
`group_add`. Files are created with mode `0640` subject to the process umask.

Paste a PNG or JPEG in the terminal. WeTTY inserts the host path and generated filename
without pressing Enter. The browser sends no image data to the SSH session. Up to four sessions
can hold uploads, each limited to 100 images or 50 MiB, with a 5 MiB limit per image.
Copy files you want to keep elsewhere. WeTTY deletes each upload when the WebSocket
closes or after 24 hours, whichever comes first. Expired images free up session quota.
At startup and every five minutes, WeTTY also checks the upload directory for files
left by an interrupted session. It removes only regular files matching the generated
upload names that were last modified at least 24 hours ago. It skips subdirectories
and symbolic links. Copies made by applications such as Codex are outside this cleanup.

This setting takes precedence over `WETTY_CLIPBOARD_TEST`. Leave both variables unset
to disable clipboard image uploads.
