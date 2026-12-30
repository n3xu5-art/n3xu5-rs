n3xu5 for your computer: mail, calendar and files in one window. Your computer opens them with your keys, and the
keys stay on it.

**This is an early version.** Keep a copy of files that you cannot lose. A browser shows a file larger than 96 MB as
a folder of parts, so open it with the app.

You need a n3xu5 account. Open your mail in a browser one time before you use the app, because the browser makes
your keys.

| Your computer | Download | How to open it the first time |
|---|---|---|
| Windows 10 or 11 | `n3xu5-windows-setup.exe` | Windows can say that it protected your PC. Press **More info**, then **Run anyway**. |
| Mac (macOS 11 or newer) | `n3xu5-macos.dmg` | Drag n3xu5 to Applications and open it. The Mac refuses one time. Open **System Settings**, **Privacy & Security**, and press **Open Anyway**. |
| Ubuntu, Debian, Mint | `n3xu5-linux-x86_64.deb` | Open the file and press **Install**. |
| Other Linux | `n3xu5-linux-x86_64.AppImage` | In the properties of the file, permit it to run as a program. Then open it. |

On a computer with an ARM processor and Linux, use the files with `aarch64`.

Windows and the Mac ask because the app has no paid signature. A paid signature shows a legal name, and n3xu5 does
not use one. To make sure that a file is ours, compare it with `SHA256SUMS.txt`, or run
`gh attestation verify <file> -R n3xu5-art/n3xu5-rs`. That shows that GitHub built it from the source here.
