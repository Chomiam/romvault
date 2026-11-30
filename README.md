# RomVault

Bibliothèque web de ROMs compatible **ES-DE (EmulationStation Desktop Edition)** avec backend **Rust (Axum + SQLite)**, interface web moderne (**React + Vite + Tailwind**), scraping **ScreenScraper API v2**, intégration **RetroAchievements** et importateur intelligent avec détection automatique et fallback manuel.

## Fonctionnalités

- **Authentification & Comptes** : écran de création du compte Administrateur lors du premier lancement sur le réseau local, connexion sécurisée (Argon2 + JWT en cookie `HttpOnly`), gestion des utilisateurs.
- **Arborescence ES-DE (46 systèmes)** : création automatique de l'arborescence des dossiers reconnus par ES-DE et détection/scan des ROMs déjà présentes.
- **Interface stylisée** : vue par console, recherche, filtres, fiches détaillées avec jaquettes/screenshots/synopsis, téléchargement direct des ROMs.
- **ScreenScraper API v2** : scraping par empreinte (CRC32/MD5/SHA1) ou par nom, mise en cache locale des médias.
- **RetroAchievements** : détection automatique des jeux compatibles et affichage de la liste des succès et points.
- **Importation dédiée** : glisser-déposer multi-fichiers avec upload par morceaux (32 Mio), inspection d'archives (`7zz`) et binaire, **pré-scraping et prévisualisation avant validation finale**, regroupement automatique **Base / Update / DLC** et **intervention manuelle** pour les ROMs ambiguës.

## ScreenScraper API v2 & Conformité aux Conditions d'Utilisation

RomVault intègre un client **ScreenScraper API v2** conçu pour respecter strictement les règles et limites imposées par ScreenScraper, tout en proposant un scraping gratuit sans clé API (Hasheous + Libretro Thumbnails + Wikipédia) tant que vos clés ScreenScraper ne sont pas configurées.

### Prérequis API v2
- Un compte utilisateur ScreenScraper (`ssid` / `sspassword`).
- Des identifiants développeur (`devid` / `devpassword`), obligatoires sur chaque requête API v2 (attribués gratuitement via le Discord officiel ScreenScraper).
- Tous les identifiants sont **chiffrés au repos en AES-256-GCM** dans SQLite et ne sont jamais renvoyés en clair au navigateur.
- Le paramètre `softname=RomVault` est systématiquement envoyé sur chaque appel, ainsi que le type de support exact (`romtype=iso` pour les images disque/Switch/Wii U et `romtype=rom` pour les cartouches).

### Limitations et garde-fous mis en place
Pour éviter toute surcharge des serveurs ScreenScraper et garantir la conformité avec leurs CGU :

| Mécanisme | Comportement dans RomVault |
| --- | --- |
| **Concurrence stricte (1 thread)** | Un sémaphore global (`Semaphore::new(1)`) limite RomVault à **1 seule requête simultanée** vers ScreenScraper (respecte la limite gratuite `maxthreads = 1`). |
| **Espacement minimum** | Délai minimum forcé de **1,2 seconde (`1200 ms`)** entre deux requêtes consécutives, même lors d'un import ou d'un scan massif. |
| **Circuit breaker automatique** | Mise en pause globale immédiate dès qu'un code de limitation ou de surcharge est renvoyé par l'API :<br>• **HTTP `429`** (limite de threads/requêtes) → pause **60 secondes**<br>• **HTTP `423`** (serveurs fermés ou surchargés) → pause **15 minutes**<br>• **HTTP `426` / `431`** (restriction API) → pause **30 minutes**<br>• **HTTP `430`** (quota journalier atteint) → pause **1 heure** |
| **Cache local des médias** | Les jaquettes, screenshots, fanarts et logos téléchargés sont stockés localement dans `/data/media/` et ne sont **jamais re-téléchargés** s'ils existent déjà sur le disque. |
| **Identification prioritaire par empreinte** | Envoi des empreintes (`crc`, `md5`, `sha1`, taille exacte et nom du fichier) afin d'éviter les recherches textuelles inutiles et de maximiser la précision dès le premier appel. |
| **Fallback sans surcharge** | En l'absence de clés `devid`/`devpassword` ou pendant une pause automatique du circuit breaker, RomVault bascule automatiquement sur les sources gratuites (Hasheous, Libretro Thumbnails, Wikipédia) sans solliciter ScreenScraper. |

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
