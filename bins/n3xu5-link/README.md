# n3xu5-link

This program puts the Jellyfin on your computer at `media.<your handle>.n3xu5.art`. You can use it there, and so can the people that you choose. All of you sign in with n3xu5
accounts.

The program connects from your computer to n3xu5, and waits. So you open no port on your router, and join no private network. n3xu5 can reach only that Jellyfin on your computer, and
nothing else.

Your films stay with you. What a person watches goes through the server of n3xu5, and the server does not keep it. Share only what you have the right to share.

## Set it up

1. Open [n3xu5.art/watch](https://n3xu5.art/watch). Below **Your own server**, make its key. The page shows the key one time. Keep it safe, like a password.
2. Put the key in a file that only you can read.
3. Start the program on the computer with your Jellyfin:

   ```
   n3xu5-link --key-file ~/.config/n3xu5-link.key
   ```

   It says `Connected to n3xu5.art.` Do not stop it. If Jellyfin is not on port 8096 of this computer, give its address: `--jellyfin 192.168.1.20:8096`.
4. Open the Watch page again, and press **connect it**. It shows six digits.
5. In your Jellyfin, sign in as its administrator. Tap your picture at the top right, and then **Quick Connect**. If you are on a page of settings that does not have it, tap the picture
   again there.
6. Type the six digits.

**To take it back,** press **take n3xu5's key back** on the Watch page, and stop the program.

## Build it

`cargo build --release -p n3xu5-link` makes `target/release/n3xu5-link`. On Linux, it needs OpenSSL 3. On Windows and macOS, it uses what the system has.

## Start it automatically (Linux, systemd)

1. Copy the program to `~/.local/bin/n3xu5-link`.
2. Write the file `~/.config/systemd/user/n3xu5-link.service`:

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

3. Run `systemctl --user enable --now n3xu5-link`.
4. Run `loginctl enable-linger`. Then the program also runs when you are signed out.
