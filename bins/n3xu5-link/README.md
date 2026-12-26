# n3xu5-link

Puts the Jellyfin on your computer at `media.<your handle>.n3xu5.art`, for you and the people you
choose, signed in with n3xu5 accounts.

It calls out to n3xu5 and waits. You open no port on your router and join no private network, and
n3xu5 can reach nothing on your computer but that Jellyfin. Films stay with you: what someone watches
passes through n3xu5's server on its way to them and isn't kept. Share only what you may share.

## Set it up

1. On [n3xu5.art/watch](https://n3xu5.art/watch), under **Your own server**, make its key. It is
   shown once. Treat it like a password.
2. Run the program beside your Jellyfin, with the key in a file only you can read:

   ```
   n3xu5-link --key-file ~/.config/n3xu5-link.key
   ```

   It says `Connected to n3xu5.art.` Leave it running. If Jellyfin isn't on this computer's port
   8096, say where it is: `--jellyfin 192.168.1.20:8096`.
3. Open the Watch page again and press **Connect it**. It shows six digits. Enter them in your
   Jellyfin, signed in as its administrator: tap your picture at the top right, then **Quick Connect**. On
   a page of settings that doesn't list it, tap the picture again there.

To take it all back: **Take n3xu5's key back** on the Watch page, and stop the program.

## Build it

`cargo build --release -p n3xu5-link` gives `target/release/n3xu5-link`. On Linux it needs OpenSSL 3;
on Windows and macOS it uses the system's own.

## Keep it running (Linux, systemd)

`~/.config/systemd/user/n3xu5-link.service`:

```ini
[Unit]
Description=My Jellyfin at n3xu5
After=network-online.target

[Service]
ExecStart=%h/.local/bin/n3xu5-link --key-file %h/.config/n3xu5-link.key
Restart=always
RestartSec=10
NoNewPrivileges=yes
ProtectSystem=strict

[Install]
WantedBy=default.target
```

Then `systemctl --user enable --now n3xu5-link`, and `loginctl enable-linger` so it runs while you
are signed out.
