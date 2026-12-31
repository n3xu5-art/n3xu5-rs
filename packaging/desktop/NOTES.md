**This is an early test version.** One person has signed in to the live n3xu5 with this app, on Linux. On Windows and Mac, we know only that the app opens. Keep a copy of files that you cannot lose.

n3xu5 for your computer: mail, calendar and files in one window. Your computer opens them with your keys, and the keys stay on it.

## Download

| Your computer | File | How to open it the first time |
|---|---|---|
| Windows 10 or 11 | `n3xu5-windows-setup.exe` | Windows can say that it protected your PC. Press **More info**, then **Run anyway**. |
| Mac (macOS 11 or newer) | `n3xu5-macos.dmg` | Drag n3xu5 to Applications and open it. The Mac refuses one time. Open **System Settings**, **Privacy & Security**, and press **Open Anyway**. |
| Ubuntu, Debian, Mint | `n3xu5-linux-x86_64.deb` | Open the file and press **Install**. |
| Fedora, openSUSE | `n3xu5-linux-x86_64.rpm` | Open a terminal in the folder of the file. Fedora: `sudo dnf install ./n3xu5-linux-x86_64.rpm`. openSUSE: `sudo zypper install --allow-unsigned-rpm ./n3xu5-linux-x86_64.rpm`. |
| Arch Linux | `n3xu5-linux-x86_64.pkg.tar.zst` | Open a terminal in the folder of the file: `sudo pacman -U n3xu5-linux-x86_64.pkg.tar.zst`. |
| Other Linux | `n3xu5-linux-x86_64.AppImage` | In the properties of the file, permit it to run as a program. Then open it. |

On a computer with an ARM processor and Linux, use the files with `aarch64`.

You need a n3xu5 account. Open your mail in a browser one time before you use the app, because the browser makes your keys.

## What works

- Read, search and write mail. Mark letters or put them in the trash, one or many, and undo it.
- See a letter with its Markdown, and save the files that came with it.
- Copy and paste with other programs, in each field.
- See the calendar, and add, change and delete events.
- Upload files and full folders, download files, and move, rename and delete them. The app can also empty the trash of Drive.
- Open the folders that others share with you, or that you share, and add, download and change the files in them. To share a folder, use the browser.
- Large files go in parts. If the connection stops, the app continues where it was. A browser shows a file larger than 96 MB as a folder of parts, so open it with the app.
- Keep one folder on your computer the same as one folder in Drive, while the app is open. Start with a new, empty folder.
- The app looks like the website, and it uses the same words.

## What waits for the next n3xu5 update

The app has these, but the server at n3xu5.art does not have its part yet. Until then, use the browser:

- Files in the letters that you write, and Markdown in them.
- Letters older than the newest 200, and the mail trash.
- Your clock, time zone, look and text size from the settings of the website.

## What is not there yet

- Sent mail, and drafts.
- To share a folder, and to choose the people in it.
- Import of mail from a different service.
- Emoji, and letters of Chinese, Japanese, Korean, Arabic, Hebrew and Indic languages. They show as empty boxes, but the app keeps them.

## Is the file ours?

Windows and the Mac ask because the app has no paid signature. A paid signature shows a legal name, and n3xu5 does not use one. To make sure that a file is ours, compare it with `SHA256SUMS.txt`, or run `gh attestation verify <file> -R n3xu5-art/n3xu5-rs`. That shows that GitHub built it from the source here.

The app has `LICENSES.txt` in it, with the licences of its libraries and fonts.
