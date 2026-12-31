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
        sys.exit(f"Aucun compte trouvé dans {path}. Connecte-toi d'abord dans Horizon sur ce PC.")


def secrets(uuid):
    try:
        found = subprocess.run(
            ["secret-tool", "lookup", "service", SERVICE, "account", uuid],
            capture_output=True, text=True, timeout=60,
        )
    except FileNotFoundError:
        sys.exit("Il manque secret-tool. Sur Arch : sudo pacman -S libsecret")
    except subprocess.TimeoutExpired:
        sys.exit("Le trousseau n'a pas répondu. Déverrouille-le puis relance.")
    try:
        return json.loads(found.stdout)
    except ValueError:
        sys.exit("Le trousseau n'a pas la connexion de ce compte (le launcher l'a peut-être mise "
                 "dans son fichier chiffré). Envoie-moi ce message, rien d'autre.")


def session(who, kept, now):
    if kept.get("sign_in_required") or kept.get("minecraft_expires_at", 0) <= now + 300:
        sys.exit("La session est expirée. Lance le jeu une fois depuis Horizon sur ce PC, "
                 "ferme-le, puis relance ce script.")
    out = {"name": who["name"], "uuid": who["uuid"], "user_type": "msa",
           "access_token": kept["minecraft_token"]}
    if kept.get("xuid"):
        out["xuid"] = kept["xuid"]
    return out


def main():
    if len(sys.argv) != 2:
        sys.exit("Usage : python3 ps4-session.py <adresse de la PS4>")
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
        sys.exit(f"Envoi impossible ({error}). Le serveur FTP de GoldHEN est-il activé ?")
    hours = (kept["minecraft_expires_at"] - now) / 3600
    print(f"Envoyé. La PS4 jouera en tant que {who['name']} pendant environ {hours:.0f} h. "
          "Relance le jeu sur la PS4.")


if __name__ == "__main__":
    main()
