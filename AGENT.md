# AGENT.md — Guide d'ingénierie pour les agents IA (RomVault)

Ce document sert de référence technique pour tout agent IA intervenant sur **RomVault**. Il décrit l'architecture, les conventions, les workflows recommandés et surtout les **pièges critiques déjà rencontrés et corrigés** à ne jamais réintroduire.

---

## 1. Vue d'ensemble du projet

**RomVault** est un gestionnaire web auto-hébergé de bibliothèque de ROMs compatible **ES-DE (EmulationStation Desktop Edition)** :

- **Backend** : Rust (`axum`, `tokio`, `rusqlite` + `r2d2`, `reqwest`, `argon2`, `jsonwebtoken`, `aes-gcm`, `webauthn-rs`).
- **Frontend** : React 18, TypeScript, Vite 6, Tailwind CSS v4, Lucide icons.
- **Base de données** : SQLite en mode WAL (`/data/romvault.db`), pool `r2d2` (24 connexions).
- **Déploiement** : conteneur Docker multi-stage (`node:22-alpine` → `rust:1-trixie` → `debian:trixie-slim` avec `7zip`, `mame-tools` (`chdman`), `dolphin-emu` (`dolphin-tool`)).

---

## 2. Architecture & Carte des fichiers

### Backend (`backend/src/`)

| Fichier | Responsabilité |
| --- | --- |
| `main.rs` | Bootstrap Axum, montage des routes, `DefaultBodyLimit`, démarrage des tâches de fond (janitor staging, recovery compression, vérificateur d'update Docker, shutdown `SIGTERM`). |
| `db.rs` | Initialisation du pool SQLite `r2d2` (`with_init` pour `PRAGMA`), migrations idempotentes, chiffrement AES-256-GCM des secrets (`encrypt_secret` / `decrypt_secret`), gestion `settings`. |
| `models.rs` | Structs sérialisables (`Game`, `GameExtra`, `User`, `UserProfile`, `Settings`, etc.). |
| `auth.rs` | Inscription/login, cookies JWT `HttpOnly`, Argon2, extracteurs `AuthUser` & `AdminUser`, gestion utilisateurs/permissions, Single Logout OIDC. |
| `oidc.rs` | Intégration SSO OpenID Connect / Authentik (découverte `.well-known` + cache `JWKS`, Authorization Code + PKCE S256, vérification JWT/nonce/audience, `UserInfo`, JIT provisioning, liaison e-mail/profil, synchronisation des groupes, protection dernier admin). |
| `security.rs` | Profil utilisateur (avatars, bannières, stats, badges/XP, passkeys WebAuthn, TOTP 2FA), validation SSRF/OOM (`download_public_image_bytes`), résolution des clés RA par utilisateur. |
| `systems.rs` | Catalogue des **46 systèmes ES-DE**, extensions reconnues, politiques de compression par console, inspection sécurisée d'archives (`7z`). |
| `content_kind.rs` | Détection `base` / `update` / `dlc`, extraction binaire TitleID Switch PFS0 (`.nsp`/`.7z`), normalisation NFD/NFC, regroupement et consolidation des coquilles `pending://`. |
| `scanner.rs` | Scan de `/roms` selon l'arborescence ES-DE, détection de région/langues, purge des doublons Base ↔ Extra. |
| `importer.rs` | Upload chunked résumable (`?offset=`), validation intégrité/headers, déduplication cross-format 5 couches (`content_fingerprint`), staging + janitor, commit atomique. |
| `scraper.rs` | Client **ScreenScraper API v2** (sémaphore 1 thread, espacement 1,2 s, circuit breaker), fallback IGDB + sources gratuites (Hasheous, Libretro Thumbnails, Wikipédia). |
| `scrape_manager.rs` | Gestion des batches de scraping en arrière-plan et de leur progression SSE/polling. |
| `retroachievements.rs` | Intégration RetroAchievements **par utilisateur** (`build_profile_ra_summary`, `check_game_retroachievements`), cache par console. |
| `storage.rs` | Statistiques disques (`statvfs`) et occupation par console. |
| `compressor.rs` | Pipeline de compression intelligent (CHD CD/DVD, RVZ, ZIP Ultra, 7z LZMA2, NSZ), journalisation SQLite crash-safe (`compression_journal`), throttling CPU/IO (`nice +19`, `ionice`, profils `eco`/`balanced`/`performance`). |
| `bios.rs` | Catalogue des 19 systèmes nécessitant un BIOS, auto-identification (MD5, PS2 `ROMVER`, Switch `prod.keys` / Firmware `.zip`, PS3/Vita `SCEUF`), upload & scan non-destructif. |
| `updater.rs` | Vérification périodique sur le registre OCI Forgejo, pull Docker en streaming via `/var/run/docker.sock`, auto-mise à jour avec rollback (`--self-update-helper`). |
| `routes.rs` | Endpoints principaux (consoles, jeux, médias, extras, stats, déclenchement RA). |

### Frontend (`frontend/src/`)

| Fichier | Responsabilité |
| --- | --- |
| `App.tsx` | Layout principal, barre latérale fixe (version + raccourci Forgejo), polling global, gestion session & logout. |
| `api.ts` & `types.ts` | Client HTTP centralisé et contrats TypeScript miroirs du backend. |
| `components/ProfileTopBar.tsx` | Bandeau profil épinglé en haut de page (bannière, avatar/niveau, barre d'XP, badges, compteur RetroAchievements, mode compact/étendu). |
| `components/ProfileView.tsx` | Personnalisation profil, avatars/bannières multi-sources, **configuration personnelle RetroAchievements**, passkeys/2FA, export Gamer Card PNG. |
| `components/ProfileAvatar.tsx` | Composants partagés `ProfileAvatar` et `ProfileBannerBackground`. |
| `components/DashboardView.tsx` & `LibraryView.tsx` & `GameDetailModal.tsx` | Tableau de bord, bibliothèque filtrable, fiche jeu détaillée (médias, extras DLC/Updates, trophées RA). |
| `components/ImportView.tsx`, `ImportHistoryTable.tsx`, `UploadSpeedChart.tsx` | Pipeline d'importation drag-and-drop avec vitesse en temps réel et résolution manuelle. |
| `components/StorageView.tsx` & `CompressionFloatingWidget.tsx` | Analyse du stockage, sélection/lancement de la compression intelligente, bannière de reprise après crash. |
| `components/BiosView.tsx` | Gestionnaire de BIOS par console/région avec statut de complétude. |
| `components/SettingsView.tsx` & `AdminDashboardView.tsx` | Paramètres globaux (ScreenScraper, IGDB, sécurité) et administration des comptes. |
| `components/UpdateFloatingWidget.tsx` | Widget admin de mise à jour Docker en 1 clic (positionné au-dessus du pied de sidebar). |

---

## 3. Environnement de développement, Tests & Déploiement

### Poste de développement local
- **Rust (`cargo` / `rustc`)** : disponible localement. Toujours exécuter avant tout commit :
  ```bash
  cargo test --manifest-path backend/Cargo.toml
  ```
- **Node / npm / tsc / Docker** : peuvent être absents du poste local. La compilation TypeScript/Vite (`tsc && vite build`) et le build release Rust sont vérifiés lors du `docker compose up -d --build` sur le NAS. **Vérifier rigoureusement les types TypeScript, imports et balises JSX** à chaque édition frontend.

### Déploiement NAS & Dépôts
- **Forgejo (origin)** : `ssh://git@192.168.1.15:2222/chomiam/romvault.git` (branche `main`).
- **NAS de production** : `chomiam@192.168.1.15`, répertoire `/mnt/nvme/docker/romvault`.
  ```bash
  ssh -o BatchMode=yes chomiam@192.168.1.15 "cd /mnt/nvme/docker/romvault && git pull --ff-only && docker compose up -d --build"
  ```
- **Vérification post-déploiement obligatoire** :
  ```bash
  ssh -o BatchMode=yes chomiam@192.168.1.15 "docker ps --filter name=romvault --format '{{.Names}} {{.Status}}' && curl -fsS -o /dev/null -w 'HTTP %{http_code}\n' http://127.0.0.1:4567/ && docker logs --tail 25 romvault"
  ```

---

## 4. Bonnes pratiques & Stratégie multi-agents

1. **Parallélisation sans conflit** : lors de tâches multi-modules, découper le travail en subagents avec **propriété de fichiers strictement disjointe** (ex. Backend Core vs Backend Stockage/BIOS/Updater vs Frontend). Ne jamais modifier le même fichier depuis deux subagents en parallèle.
2. **Tests de non-régression systématiques** : chaque bug corrigé ou fonctionnalité critique backend doit s'accompagner d'un test unitaire ciblé dans le module concerné (`#[cfg(test)] mod tests`).
3. **Zero warning** : maintenir `cargo test` et `cargo build --release` sans warning dans `backend/src/`.
4. **Skills & outils** :
   - Utiliser des subagents `research` en lecture seule pour auditer de larges zones avant d'éditer.
   - Utiliser le subagent `browser` pour inspecter le rendu visuel réel ou capturer des captures d'écran de l'application déployée.
   - Communiquer avec l'utilisateur en français, de manière concise, avec des liens cliquables `file://`.

---

## 5. Pièges connus & Erreurs à NE PAS reproduire

### Frontend (React / TypeScript / Tailwind v4)
- **Boucle infinie API dans `App.tsx` / `ProfileView.tsx`** : ne **jamais** passer une fonction inline non mémoïsée en prop (`onProfileChanged`) utilisée dans les dépendances d'un `useCallback`/`useEffect`, et ne **jamais** mettre l'objet `user` entier en dépendance des `useEffect` de polling global. Utiliser `useCallback` (en retournant `prev` inchangé si les valeurs n'ont pas bougé), `useRef` côté enfant, et `[user?.id]` côté `App.tsx`. Un tel bug sature le pool SQLite et provoque des erreurs HTTP 500 après 30 s.
- **Conflit Tailwind CSS v4 `relative` vs `absolute`** : ne jamais placer `relative` et `absolute` ensemble dans `className` (ex. sur `ProfileBannerBackground`), car l'ordre de génération CSS v4 peut faire prévaloir `relative` et casser les arrière-plans positionnés.
- **Fuite d'état au logout** : `handleLogout` doit toujours être dans un `try { await api.logout(); } finally { ... }` qui réinitialise intégralement `user`, `profile`, `consoles`, `stats`, `jobs`, `scrapeBatch`, `compressBatch`, `selectedConsoleId`, `selectedGameId` et `tab`.
- **Widgets flottants** : les widgets bas-droite (`CompressionFloatingWidget`, `ScrapeFloatingWidget`) sont empilés dans un unique conteneur `flex-col` dans `App.tsx`. Le widget bas-gauche (`UpdateFloatingWidget`) doit conserver un dégagement suffisant (`lg:bottom-[60px]`) pour ne jamais chevaucher le pied de barre latérale (version + lien Forgejo).

### Base de données SQLite (`db.rs`)
- **PRAGMA sur toutes les connexions** : `PRAGMA foreign_keys = ON; PRAGMA busy_timeout = 10000;` doit **impérativement** rester dans `SqliteConnectionManager::file(db_path).with_init(...)`. L'exécuter une seule fois sur `pool.get()` n'affecte qu'1 connexion sur 24 et casse `ON DELETE CASCADE` ainsi que la gestion de `SQLITE_BUSY`.
- **Requêtes paramétrées uniquement** : ne jamais interpoler `system_id` ou des identifiants dans une chaîne SQL ; utiliser exclusivement des paramètres `?`.

### Sécurité & Permissions (`security.rs`, `auth.rs`, `routes.rs`, `importer.rs`)
- **SSRF & OOM sur téléchargement d'URL** : toute récupération d'image externe (avatar, bannière, média jeu) doit passer par `security::download_public_image_bytes(url, max_bytes)` (bloque RFC1918, loopback, link-local, CGNAT, ULA, IPv4-mapped IPv6, credentials dans l'URL, redirections privées, et lit en streaming borné).
- **Contrôle d'accès** :
  - `PUT /api/users/{id}/password` est strictement réservé à `AdminUser` (un utilisateur standard doit passer par `PUT /api/profile/password` qui vérifie `current_password`).
  - Les routes d'édition de médias, suppression média, vérification RA manuelle et gestion de batch scrape doivent vérifier `auth.can_edit_metadata || auth.is_admin()`.
- **Path Traversal** : avant tout `fs::remove_dir_all` sur un dossier de job staging, valider `Uuid::parse_str` **et** vérifier la contenance après `canonicalize()`.
- **Secrets au repos** : toutes les clés API (`ss_password`, `igdb_client_secret`, `oidc_client_secret`, `users.ra_api_key_enc`) doivent être chiffrées via `encrypt_secret` (AES-256-GCM) et **jamais** renvoyées en clair dans les réponses JSON (exposer un booléen `*_set`).

### Compression & Stockage (`compressor.rs`, `StorageView.tsx`)
- **Crash recovery atomique** : `compression_journal.stage = 'committed'` doit être écrit dans la **même transaction SQLite** que `UPDATE games`/`game_extras`. En reprise au démarrage, si la DB pointe déjà vers `target_path` (ou `stage == 'committed'`), préserver `target_path` et supprimer `source_path` — **jamais l'inverse**.
- **Concurrence des workers** : conserver un token d'annulation `Arc<AtomicBool>` par `run_id` et la garde RAII `WORKER_ACTIVE` pour empêcher deux workers de tourner en parallèle après un `cancel` + `start` rapide.
- **Throttling NAS** : toujours lancer les binaires lourds (`7z`, `chdman`, `dolphin-tool`, `nsz`) avec `nice +19`, `ionice`, plafond de threads par profil CPU (`eco`/`balanced`/`performance`), et dans un process group dédié (`setpgid(0, 0)`) tué via `kill(-pid, SIGKILL)`.
- **Filtre vide `item_keys`** : ne considérer `has_explicit = true` que si la liste est non vide ; côté frontend, un clic sur « Optimiser » par console doit envoyer `item_keys: undefined`, pas `[]`.
- **Encodage `.cue` / `.gdi` & `.m3u`** : lire `.cue`/`.gdi` via `fs::read` + `String::from_utf8_lossy` (support Latin-1/Shift-JIS) ; lors de la réécriture des `.m3u` du dossier parent, vérifier que le chemin résolu correspond bien au sous-dossier du jeu converti.

### BIOS (`bios.rs`, `main.rs`)
- **Scan non-destructif** : `scan_bios_dir` ne doit **jamais** supprimer un fichier BIOS du disque (`remove_replaced_file = false`). Seul un upload géré remplace l'ancien fichier du même slot.
- **Uploads multipart** : ne jamais avaler silencieusement `Err(MultipartError)` (sinon un fichier tronqué est accepté). Conserver la limite de `/bios/upload` à 2 Gio.
- **Inspecteurs binaires** : vérifier `data.len() >= 14` dans `inspect_ps2_romver_bytes` ; normaliser `system_id` en minuscules (`sys_def.system_id`) ; décoder les `.PUP` PS Vita en **Little-Endian** (PS3 en Big-Endian).

### Importateur, Scanner, Scraper & RetroAchievements
- **UTF-8 safe** : dans `content_kind.rs`, ne jamais trancher une `String` par indices d'octets bruts sans `is_char_boundary` / `is_ascii()`.
- **Upload chunked** : `write_chunk_at_offset` ne doit jamais tronquer un fichier sur un retry hors-ordre et doit refuser tout dépassement de `job.file_size`. Utiliser des `UPDATE ... WHERE status = ...` atomiques pour `complete_chunk_upload` et `commit_ready_jobs`. Déporter les copies disque lourdes dans `spawn_blocking` hors connexion SQLite.
- **Archives `7z`** : toujours passer `"-p"`, `"--"` et `.stdin(Stdio::null())` pour éviter les blocages sur archives chiffrées ou l'injection de flags via nom de fichier commençant par `-`.
- **RetroAchievements par utilisateur** : la configuration RA (`ra_username`, `ra_api_key_enc`) appartient exclusivement à la table `users` (interface dans **Mon Profil**, jamais dans **Configuration**). Ne jamais effacer `ra_achievements` si `API_GetGameExtended.php` échoue.
- **ScreenScraper** : respecter strictement le sémaphore 1 thread, l'espacement 1,2 s et le circuit breaker ; en cas d'erreur ScreenScraper, logger un warning et laisser le fallback IGDB/Free prendre le relais.

### Auto-Update Docker (`updater.rs`)
- **Flux chunked HTTP** : toujours exiger le bloc terminal `0\r\n` (`saw_terminator == true`) avant de déclarer un pull ou une réponse Docker réussie.
- **Recréation de conteneur** : filtrer `ROMVAULT_VERSION=`, `ROMVAULT_GIT_SHA=` et `ROMVAULT_BUILD_TIME=` de `Config.Env` pour hériter des métadonnées de la nouvelle image, et préserver `Aliases`/`IPAMConfig` sur les réseaux Docker secondaires.

### Limites légales & éthiques
- RomVault est un gestionnaire de bibliothèque personnelle pour copies légales. **Ne jamais** implémenter de boutiques de téléchargement de ROMs protégées ni d'intégrations débrideurs/piratage.

---

## 6. Checklist avant tout commit / déploiement

- [ ] `cargo test --manifest-path backend/Cargo.toml` passe à 100 % avec 0 warning dans `backend/src/`.
- [ ] Aucun secret, token, mot de passe ou chemin personnel sensible n'est commité.
- [ ] Les nouveaux comportements critiques ont un test unitaire de non-régression.
- [ ] Après `git push`, `docker compose up -d --build` sur le NAS réussit (`tsc && vite build` + `cargo build --release`) et `http://192.168.1.15:4567/` répond `HTTP 200` sans erreur dans `docker logs`.
