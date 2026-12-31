#!/usr/bin/env python3
"""Lets the PS4 play as the account your PC's Horizon launcher is signed in to.

Run on the PC:  python3 ps4-session.py <PS4 address>
The PS4 needs GoldHEN's FTP server on (port 2121).

What is sent, straight to your PS4 over your own network: your player name, UUID and the
Minecraft access token the launcher already holds, which lasts about a day. Your Microsoft
password and the token that renews the sign-in never leave the PC. FTP is not encrypted, and
whatever runs on the PS4 can read the file: only do this on your home network.
"""

import io
import json
import os
import subprocess
import sys
import time
from ftplib import FTP
from pathlib import Path

SERVICE = "dev.playhorizon.launcher"
TARGET = "/data/horizon/ps4-session.json"


def data_dir():
    home = os.environ.get("HORIZON_LAUNCHER_HOME")
    if home:
        return Path(home)
    base = os.environ.get("XDG_DATA_HOME") or Path.home() / ".local" / "share"
    return Path(base) / "horizon-launcher"


def account():
    path = data_dir() / "accounts.json"
    try:
        saved = json.loads(path.read_text())
        accounts = saved["accounts"]
        chosen = saved.get("selected")
        return next((a for a in accounts if a["uuid"] == chosen), accounts[0])
    except (OSError, ValueError, KeyError, IndexError):
        sys.exit(f"No account found in {path}. Sign in to Horizon on this PC first.")


def secrets(uuid):
    try:
        found = subprocess.run(
            ["secret-tool", "lookup", "service", SERVICE, "account", uuid],
            capture_output=True, text=True, timeout=60,
        )
    except FileNotFoundError:
        sys.exit("secret-tool is missing. It comes with libsecret (on Arch: sudo pacman -S libsecret).")
    except subprocess.TimeoutExpired:
        sys.exit("The keyring did not answer. Unlock it and run this again.")
    try:
        return json.loads(found.stdout)
    except ValueError:
        sys.exit("The keyring has no sign-in for this account (the launcher may keep it in its "
                 "encrypted file instead, which this script cannot read).")


def session(who, kept, now):
    if kept.get("sign_in_required") or kept.get("minecraft_expires_at", 0) <= now + 300:
        sys.exit("The session expired. Start the game once from Horizon on this PC, close it, "
                 "then run this again.")
    out = {"name": who["name"], "uuid": who["uuid"], "user_type": "msa",
           "access_token": kept["minecraft_token"]}
    if kept.get("xuid"):
        out["xuid"] = kept["xuid"]
    return out


def main():
    if len(sys.argv) != 2:
        sys.exit("Usage: python3 ps4-session.py <PS4 address>")
    who = account()
    now = time.time()
    kept = secrets(who["uuid"])
    body = json.dumps(session(who, kept, now)).encode()
    try:
        with FTP() as ftp:
            ftp.connect(sys.argv[1], 2121, timeout=15)
            ftp.login()
            ftp.storbinary(f"STOR {TARGET}", io.BytesIO(body))
    except OSError as error:
        sys.exit(f"Could not send ({error}). Is GoldHEN's FTP server on?")
    hours = (kept["minecraft_expires_at"] - now) / 3600
    print(f"Sent. The PS4 will play as {who['name']} for about {hours:.0f} h. "
          "Restart the game on the PS4.")


if __name__ == "__main__":
    main()
