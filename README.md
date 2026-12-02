# RomVault

<p align="center">
  <strong>Bibliothèque web auto-hébergée de ROMs compatible ES-DE (EmulationStation Desktop Edition)</strong><br />
  Backend <strong>Rust (Axum + SQLite)</strong> · Frontend <strong>React 18 + TypeScript + Tailwind CSS v4</strong> · Docker prêt pour NAS
</p>

---

## Aperçu de l'interface

### Tableau de bord & bandeau profil épinglé
![Tableau de bord RomVault](docs/screenshots/dashboard.png)

### Bibliothèque par console & fiches de jeux
![Bibliothèque RomVault](docs/screenshots/library.png)

### Stockage & compression intelligente
![Stockage et compression intelligente](docs/screenshots/storage.png)

### Gestionnaire de BIOS, Firmwares & Clés
![Gestionnaire de BIOS](docs/screenshots/bios.png)

### Profil utilisateur, RetroAchievements & Gamer Card
![Profil utilisateur et RetroAchievements](docs/screenshots/profile.png)

---

## Fonctionnalités principales

### Bibliothèque ES-DE & Scraping multi-sources
- **Arborescence ES-DE complète (46 systèmes)** : création automatique des dossiers reconnus par ES-DE, scan incrémental, détection de régions/langues et téléchargement direct des ROMs.
- **Regroupement automatique Base / Update / DLC** : inspection binaire des en-têtes Switch PFS0 (`.nsp` / `.7z`), normalisation Unicode NFD/NFC et rattachement automatique des mises à jour et DLC au jeu de base.
- **Scraping ScreenScraper API v2 + IGDB + Sources gratuites** : identification prioritaire par empreintes (`CRC32` / `MD5` / `SHA1`), mise en cache locale des jaquettes, screenshots, fanarts et logos, avec bascule automatique sur IGDB / Hasheous / Libretro Thumbnails / Wikipédia.

### Importateur résilient
- **Upload par morceaux résumable (`?offset=`)** avec suivi en temps réel de la vitesse (`UploadSpeedChart`) et historique d'importation (`ImportHistoryTable`).
- **Validation & anti-doublon 5 couches** : détection d'archives corrompues/tronquées (`7z`), déduplication cross-format (`content_fingerprint` entre `.zip`, `.7z` et ROM brute), pré-scraping avant validation finale et résolution manuelle des ROMs ambiguës.
- **Nettoyage automatique du staging** : purge automatique des téléchargements interrompus ou expirés pour ne jamais saturer le disque.

### Stockage & Compression intelligente (crash-safe)
- **Analyse disque (`statvfs`) & par console** : visualisation rapide de l'espace libre et de l'occupation système par système.
- **Politique de compression adaptée à chaque console (46/46)** :
  - **CHD** (`chdman` CD & DVD) pour les supports optiques (PS1, PS2, PSP, Dreamcast, Saturn, Mega-CD, PC Engine CD, etc.) avec mise à jour atomique des playlists `.m3u` et gestion des fichiers `.cue`/`.gdi` (y compris non-UTF-8).
  - **RVZ** (`dolphin-tool`) pour GameCube et Wii.
  - **ZIP Ultra** pour les systèmes dont les émulateurs lisent nativement le `.zip` (avec détection et recompression des `.zip` sous-optimaux) ou **7z LZMA2** pour la compression maximale.
- **Protection NAS & reprise après crash** : exécution en basse priorité (`nice +19`, `ionice`, profils CPU `eco` / `balanced` / `performance`), journalisation SQLite atomique (`compression_journal`), récupération automatique au redémarrage après `SIGKILL` ou coupure de courant, et arrêt propre sur `SIGTERM`.

### Gestionnaire de BIOS, Firmwares & Clés
- **Catalogue ciblé des 19 consoles nécessitant un BIOS** (les consoles sans BIOS ne sont pas encombrées).
- **Auto-identification avancée** : reconnaissance par MD5 exact, parsing `ROMVER` PS2 (version/région/date), inspection `prod.keys` & `Firmware.zip` Switch, headers `SCEUF` PS3 (Big-Endian) et PS Vita (Little-Endian).
- **Scan non-destructif** du dossier BIOS et upload multi-fichiers jusqu'à 2 Gio.

### Profil utilisateur, Sécurité & RetroAchievements
- **Comptes & sécurité moderne** : Argon2id, sessions JWT en cookie `HttpOnly`, **Passkeys WebAuthn**, **2FA TOTP** avec codes de secours, contrôle fin des permissions et protection SSRF/OOM sur tous les imports d'URL.
- **Personnalisation & gamification** : avatars et bannières multi-sources (bibliothèque intégrée, DiceBear, IGDB/Wikipédia, upload ou URL), système d'XP/niveaux/badges, export **Gamer Card PNG**, et **bandeau profil épinglé en haut de page** (mode étendu ou compact).
- **RetroAchievements par utilisateur** : chaque utilisateur configure son propre pseudo et sa clé API Web RetroAchievements (chiffrée en **AES-256-GCM** en base) directement dans **Mon Profil**, avec affichage des points, trophées débloqués et rang.

### Auto-mise à jour Docker en 1 clic (Administrateurs)
- Vérification périodique des nouvelles images sur le registre OCI Forgejo, téléchargement en streaming via le socket Docker et recréation atomique du conteneur avec **rollback automatique** en cas d'échec.

---

## ScreenScraper API v2 & Conformité aux Conditions d'Utilisation

RomVault intègre un client **ScreenScraper API v2** conçu pour respecter strictement les règles et limites imposées par ScreenScraper, tout en proposant un scraping gratuit sans clé API tant que vos clés ScreenScraper ne sont pas configurées.

### Prérequis API v2
- Un compte utilisateur ScreenScraper (`ssid` / `sspassword`).
- Des identifiants développeur (`devid` / `devpassword`), obligatoires sur chaque requête API v2 (attribués gratuitement via le Discord officiel ScreenScraper).
- Tous les identifiants sont **chiffrés au repos en AES-256-GCM** dans SQLite et ne sont jamais renvoyés en clair au navigateur.
- Le paramètre `softname=RomVault` est systématiquement envoyé sur chaque appel, ainsi que le type de support exact (`romtype=iso` pour les images disque/Switch/Wii U et `romtype=rom` pour les cartouches).

### Garde-fous intégrés

| Mécanisme | Comportement dans RomVault |
| --- | --- |
| **Concurrence stricte (1 thread)** | Sémaphore global (`Semaphore::new(1)`) limitant RomVault à **1 seule requête simultanée** vers ScreenScraper. |
| **Espacement minimum** | Délai forcé de **1,2 seconde (`1200 ms`)** entre deux requêtes consécutives. |
| **Circuit breaker automatique** | Pause globale immédiate en cas de limitation :<br>• **HTTP `429`** → **60 secondes**<br>• **HTTP `423`** → **15 minutes**<br>• **HTTP `426` / `431`** → **30 minutes**<br>• **HTTP `430`** → **1 heure** |
| **Cache local des médias** | Les médias téléchargés sont stockés dans `/data/media/` et ne sont **jamais re-téléchargés** s'ils existent déjà. |
| **Fallback transparent** | En l'absence de clés ou en cas d'erreur/pause ScreenScraper, bascule automatique sur IGDB puis les sources gratuites (Hasheous, Libretro Thumbnails, Wikipédia). |

---

## Déploiement Docker Compose

```yaml
services:
  romvault:
    build:
      context: .
      dockerfile: Dockerfile
    image: romvault:latest
    container_name: romvault
    restart: unless-stopped
    user: "${PUID:-1000}:${PGID:-1000}"
    # GID du groupe 'docker' de l'hôte (ex: getent group docker | cut -d: -f3) pour l'auto-MAJ en 1 clic
    group_add:
      - "${DOCKER_GID:-108}"
    ports:
      - "${PORT:-4567}:4567"
    environment:
      - PORT=4567
      - DATA_DIR=/data
      - ROMS_DIR=/roms
      - TZ=Europe/Paris
      - SS_DEV_ID=${SS_DEV_ID:-}
      - SS_DEV_PASSWORD=${SS_DEV_PASSWORD:-}
      - UPDATE_IMAGE=${UPDATE_IMAGE:-forgejo.chomiam.ovh/chomiam/romvault:latest}
      - UPDATE_CHECK_INTERVAL_SECS=${UPDATE_CHECK_INTERVAL_SECS:-1800}
      - UPDATE_CONTAINER_NAME=${UPDATE_CONTAINER_NAME:-romvault}
    volumes:
      - ${DATA_DIR:-/mnt/nvme/docker/romvault/data}:/data
      - ${ROMS_DIR:-/mnt/storage/emulation/roms}:/roms
      # Requis uniquement pour l'auto-mise à jour depuis l'interface administrateur
      - /var/run/docker.sock:/var/run/docker.sock
```

```bash
docker compose up -d --build
```

L'application est ensuite accessible sur `http://<IP_DU_NAS>:4567`. Lors du premier lancement, créez votre compte **Administrateur** directement depuis l'interface web.

---

## Développement & Tests

```bash
# Lancer la suite complète de tests unitaires backend (Rust)
cargo test --manifest-path backend/Cargo.toml

# Compiler le frontend localement (Node 22+)
cd frontend && npm install && npm run build
```

Pour les agents IA et contributeurs, consultez [AGENT.md](AGENT.md) qui documente en détail l'architecture interne, les conventions et les pièges à éviter.
