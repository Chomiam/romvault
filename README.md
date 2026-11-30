# RomVault

Bibliothèque web de ROMs compatible **ES-DE (EmulationStation Desktop Edition)** avec backend **Rust (Axum + SQLite)**, interface web moderne (**React + Vite + Tailwind**), scraping **ScreenScraper API v2**, intégration **RetroAchievements** et importateur intelligent avec détection automatique et fallback manuel.

## Fonctionnalités

- **Authentification & Comptes** : écran de création du compte Administrateur lors du premier lancement sur le réseau local, connexion sécurisée (Argon2 + JWT en cookie `HttpOnly`), gestion des utilisateurs.
- **Arborescence ES-DE (46 systèmes)** : création automatique de l'arborescence des dossiers reconnus par ES-DE et détection/scan des ROMs déjà présentes.
- **Interface stylisée** : vue par console, recherche, filtres, fiches détaillées avec jaquettes/screenshots/synopsis, téléchargement direct des ROMs.
- **ScreenScraper API v2** : scraping par empreinte (CRC32/MD5/SHA1) ou par nom, mise en cache locale des médias.
- **RetroAchievements** : détection automatique des jeux compatibles et affichage de la liste des succès et points.
- **Importation dédiée** : glisser-déposer multi-fichiers avec barre de progression temps réel, pipeline visuel en 5 étapes, détection automatique (extension unique, contenu ZIP, en-têtes binaires, ScreenScraper) et **fallback manuel** en cas d'ambiguïté.

## Déploiement Docker Compose

```yaml
services:
  romvault:
    build: .
    image: romvault:latest
    container_name: romvault
    restart: unless-stopped
    user: "1000:1000"
    ports:
      - "4567:4567"
    environment:
      - PORT=4567
      - DATA_DIR=/data
      - ROMS_DIR=/roms
      - TZ=Europe/Paris
    volumes:
      - /mnt/nvme/docker/romvault/data:/data
      - /mnt/storage/emulation/roms:/roms
```

```bash
docker compose up -d --build
```

L'application est ensuite accessible sur `http://<IP_DU_NAS>:4567`.
