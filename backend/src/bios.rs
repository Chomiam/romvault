use axum::{
    body::Body,
    extract::{Multipart, Path as AxumPath, State},
    http::{header, HeaderMap, HeaderValue, StatusCode},
    response::IntoResponse,
    Json,
};
use chrono::Utc;
use crc32fast::Hasher as Crc32Hasher;
use md5::{Digest as _, Md5};
use rusqlite::{params, Connection};
use serde::{Deserialize, Serialize};
use sha1::Sha1;
use std::collections::HashMap;
use std::fs::{self, File};
use std::io::{Read, Write};
use std::path::{Path, PathBuf};
use std::sync::Arc;
use tokio_util::io::ReaderStream;
use walkdir::WalkDir;

use crate::audit::log_event;
use crate::auth::{AdminUser, AuthUser};
use crate::systems::find_system;
use crate::AppState;

// ============================================================================
// 1. Static BIOS / Firmware / Keys Catalog (only systems that actually need it)
// ============================================================================

#[derive(Debug, Clone, Copy)]
pub struct BiosSlotDef {
    pub slot_id: &'static str,
    pub label: &'static str,
    pub expected_filename: &'static str,
    pub kind: &'static str,      // "bios" | "firmware" | "keys"
    pub region: &'static str,    // "EU" | "US" | "JP" | "WORLD"
    pub languages: &'static str, // e.g. "EN,FR,DE,ES,IT" | "MULTI" | "JA"
    pub required: bool,
    pub expected_size: Option<u64>,
    pub known_md5s: &'static [&'static str],
}

#[derive(Debug, Clone, Copy)]
pub struct BiosSystemDef {
    pub system_id: &'static str,
    pub deployment_path: &'static str,
    pub emulator_notes: &'static str,
    pub slots: &'static [BiosSlotDef],
}

#[derive(Debug, Clone, Copy)]
pub struct KnownMd5Meta {
    pub md5: &'static str,
    pub system_id: &'static str,
    pub slot_id: &'static str,
    pub name: &'static str,
    pub version: &'static str,
    pub region: &'static str,
    pub languages: &'static str,
}

pub const BIOS_CATALOG: &[BiosSystemDef] = &[
    // Sony PlayStation 1
    BiosSystemDef {
        system_id: "psx",
        deployment_path: "ES-DE / RetroArch : bios/ (DuckStation, SwanStation, Beetle PSX)",
        emulator_notes: "Un BIOS correspondant à la région du jeu (EU/US/JP) est recommandé. PSXONPSP660.bin fonctionne en multi-régions sur la plupart des cœurs.",
        slots: &[
            BiosSlotDef {
                slot_id: "psx_scph5501",
                label: "SCPH-5501 (USA v3.0)",
                expected_filename: "scph5501.bin",
                kind: "bios",
                region: "US",
                languages: "EN",
                required: true,
                expected_size: Some(524_288),
                known_md5s: &["490f666e1afb15b7362b406ed1cea246"],
            },
            BiosSlotDef {
                slot_id: "psx_scph5502",
                label: "SCPH-5502 (Europe v3.0)",
                expected_filename: "scph5502.bin",
                kind: "bios",
                region: "EU",
                languages: "EN,FR,DE,ES,IT",
                required: false,
                expected_size: Some(524_288),
                known_md5s: &["32736f17079d0b2b7024407c39bd3050"],
            },
            BiosSlotDef {
                slot_id: "psx_scph5500",
                label: "SCPH-5500 (Japon v3.0)",
                expected_filename: "scph5500.bin",
                kind: "bios",
                region: "JP",
                languages: "JA",
                required: false,
                expected_size: Some(524_288),
                known_md5s: &["8dd7d5296a650fac7319bce665a6a53c"],
            },
            BiosSlotDef {
                slot_id: "psx_scph1001",
                label: "SCPH-1001 (USA v2.2)",
                expected_filename: "scph1001.bin",
                kind: "bios",
                region: "US",
                languages: "EN",
                required: false,
                expected_size: Some(524_288),
                known_md5s: &["924e392ed05558ffdb115408c263dccf"],
            },
            BiosSlotDef {
                slot_id: "psx_psxonpsp660",
                label: "PSXONPSP660 (Multi-régions PSP)",
                expected_filename: "PSXONPSP660.bin",
                kind: "bios",
                region: "WORLD",
                languages: "MULTI",
                required: false,
                expected_size: Some(524_288),
                known_md5s: &["c53ca5908936d412331790f4426c6c33"],
            },
        ],
    },
    // Sony PlayStation 2
    BiosSystemDef {
        system_id: "ps2",
        deployment_path: "PCSX2 / ES-DE : bios/pcsx2/ ou bios/",
        emulator_notes: "PCSX2 / LRPS2 requiert un dump BIOS PS2 de 4 Mo (SCPH-3900x / 7000x / 7700x / 9000x). La chaîne ROMVER interne identifie automatiquement la version, la région et les langues.",
        slots: &[
            BiosSlotDef {
                slot_id: "ps2_eu",
                label: "BIOS PS2 Europe (PAL)",
                expected_filename: "scph39004.bin",
                kind: "bios",
                region: "EU",
                languages: "EN,FR,DE,ES,IT,NL,PT",
                required: true,
                expected_size: Some(4_194_304),
                known_md5s: &[
                    "5302410d752400720092a35733771c6b",
                    "74679425251346b922c997367231a210",
                    "1273024189166a656a122e66a9a65392",
                    "3974c25e1e9e607314517545a1e6c5c2",
                ],
            },
            BiosSlotDef {
                slot_id: "ps2_us",
                label: "BIOS PS2 USA (NTSC-U)",
                expected_filename: "scph39001.bin",
                kind: "bios",
                region: "US",
                languages: "EN,ES,FR",
                required: false,
                expected_size: Some(4_194_304),
                known_md5s: &[
                    "d5ce2c7d119f563ce04bc04dbc3a323e",
                    "28922c703cc7d2cf856f177f2985b3a9",
                    "39e74a5c14d3d5646f76a96f5d54c864",
                ],
            },
            BiosSlotDef {
                slot_id: "ps2_jp",
                label: "BIOS PS2 Japon (NTSC-J)",
                expected_filename: "scph39000.bin",
                kind: "bios",
                region: "JP",
                languages: "JA",
                required: false,
                expected_size: Some(4_194_304),
                known_md5s: &[
                    "2a53c90f453129a97754e79460e37401",
                    "e9b2d307232346634137b29c7651153b",
                    "210b3a4b3214552699234b46750298b2",
                ],
            },
        ],
    },
    // Sony PlayStation 3
    BiosSystemDef {
        system_id: "ps3",
        deployment_path: "RPCS3 : Fichier → Installer le Firmware (PS3UPDAT.PUP)",
        emulator_notes: "RPCS3 requiert le firmware officiel PlayStation 3 (PS3UPDAT.PUP, ~200 Mo) téléchargeable directement sur le site de Sony.",
        slots: &[BiosSlotDef {
            slot_id: "ps3_firmware",
            label: "Firmware officiel PS3",
            expected_filename: "PS3UPDAT.PUP",
            kind: "firmware",
            region: "WORLD",
            languages: "MULTI",
            required: true,
            expected_size: None,
            known_md5s: &[],
        }],
    },
    // Sony PlayStation Vita
    BiosSystemDef {
        system_id: "psvita",
        deployment_path: "Vita3K : Fichier → Installer le Firmware (PSVUPDAT.PUP & PSP2UPDAT.PUP)",
        emulator_notes: "Vita3K requiert le firmware officiel PS Vita (PSVUPDAT.PUP) ainsi que le package de polices (PSP2UPDAT.PUP) pour le rendu des textes.",
        slots: &[
            BiosSlotDef {
                slot_id: "psvita_firmware",
                label: "Firmware officiel PS Vita",
                expected_filename: "PSVUPDAT.PUP",
                kind: "firmware",
                region: "WORLD",
                languages: "MULTI",
                required: true,
                expected_size: None,
                known_md5s: &[],
            },
            BiosSlotDef {
                slot_id: "psvita_font",
                label: "Pack de polices PS Vita",
                expected_filename: "PSP2UPDAT.PUP",
                kind: "firmware",
                region: "WORLD",
                languages: "MULTI",
                required: false,
                expected_size: None,
                known_md5s: &[],
            },
        ],
    },
    // Nintendo Switch
    BiosSystemDef {
        system_id: "switch",
        deployment_path: "Eden / Ryujinx / Sudachi : keys/ (prod.keys, title.keys) & firmware/ (.zip)",
        emulator_notes: "prod.keys est indispensable pour déchiffrer les jeux et activer la compression NSZ dans RomVault (synchronisé automatiquement vers data/keys/prod.keys). Le firmware (.zip) doit correspondre à la version des clés.",
        slots: &[
            BiosSlotDef {
                slot_id: "switch_prod_keys",
                label: "Clés de chiffrement (prod.keys)",
                expected_filename: "prod.keys",
                kind: "keys",
                region: "WORLD",
                languages: "MULTI",
                required: true,
                expected_size: None,
                known_md5s: &[],
            },
            BiosSlotDef {
                slot_id: "switch_title_keys",
                label: "Clés de titres (title.keys)",
                expected_filename: "title.keys",
                kind: "keys",
                region: "WORLD",
                languages: "MULTI",
                required: false,
                expected_size: None,
                known_md5s: &[],
            },
            BiosSlotDef {
                slot_id: "switch_firmware",
                label: "Firmware Nintendo Switch (.zip)",
                expected_filename: "Firmware.zip",
                kind: "firmware",
                region: "WORLD",
                languages: "MULTI",
                required: true,
                expected_size: None,
                known_md5s: &[],
            },
        ],
    },
    // Game Boy Advance
    BiosSystemDef {
        system_id: "gba",
        deployment_path: "ES-DE / RetroArch : bios/gba_bios.bin (mGBA, VBA-M, gpSP)",
        emulator_notes: "Optionnel sous mGBA mais recommandé pour la compatibilité matérielle exacte et requis par gpSP.",
        slots: &[BiosSlotDef {
            slot_id: "gba_bios",
            label: "BIOS Game Boy Advance",
            expected_filename: "gba_bios.bin",
            kind: "bios",
            region: "WORLD",
            languages: "MULTI",
            required: true,
            expected_size: Some(16_384),
            known_md5s: &["a860e8c0b6d573d191e4ec7db1b1e4f6"],
        }],
    },
    // Nintendo DS
    BiosSystemDef {
        system_id: "nds",
        deployment_path: "ES-DE / RetroArch : bios/ (melonDS, DeSmuME)",
        emulator_notes: "melonDS requiert bios7.bin (16 Ko), bios9.bin (4 Ko) et firmware.bin (256 Ko) pour le boot natif DS et le mode multijoueur.",
        slots: &[
            BiosSlotDef {
                slot_id: "nds_bios7",
                label: "ARM7 BIOS (bios7.bin)",
                expected_filename: "bios7.bin",
                kind: "bios",
                region: "WORLD",
                languages: "MULTI",
                required: true,
                expected_size: Some(16_384),
                known_md5s: &["df692a80a5b1bc90728bc3dfc76cd948"],
            },
            BiosSlotDef {
                slot_id: "nds_bios9",
                label: "ARM9 BIOS (bios9.bin)",
                expected_filename: "bios9.bin",
                kind: "bios",
                region: "WORLD",
                languages: "MULTI",
                required: true,
                expected_size: Some(4_096),
                known_md5s: &["a392174eb3e572fed6447e956bde4b25"],
            },
            BiosSlotDef {
                slot_id: "nds_firmware",
                label: "Firmware DS (firmware.bin)",
                expected_filename: "firmware.bin",
                kind: "firmware",
                region: "WORLD",
                languages: "MULTI",
                required: true,
                expected_size: Some(262_144),
                known_md5s: &[
                    "145eaef5bd3037cbc247c213bb3da1b3",
                    "e45033d9b0fa6b0de071292bba7c9d13",
                ],
            },
        ],
    },
    // Nintendo 3DS
    BiosSystemDef {
        system_id: "n3ds",
        deployment_path: "Azahar / Citra : sysdata/ (aes_keys.txt, boot9.bin)",
        emulator_notes: "aes_keys.txt permet d'exécuter les jeux 3DS chiffrés (.3ds/.cia) sans déchiffrement préalable. boot9.bin est optionnel.",
        slots: &[
            BiosSlotDef {
                slot_id: "n3ds_aes_keys",
                label: "Clés AES 3DS (aes_keys.txt)",
                expected_filename: "aes_keys.txt",
                kind: "keys",
                region: "WORLD",
                languages: "MULTI",
                required: true,
                expected_size: None,
                known_md5s: &[],
            },
            BiosSlotDef {
                slot_id: "n3ds_boot9",
                label: "ARM9 BootROM (boot9.bin)",
                expected_filename: "boot9.bin",
                kind: "bios",
                region: "WORLD",
                languages: "MULTI",
                required: false,
                expected_size: Some(65_536),
                known_md5s: &["d8941c3c5522f2b367d2d96d0f3e6022"],
            },
        ],
    },
    // Nintendo GameCube
    BiosSystemDef {
        system_id: "gc",
        deployment_path: "Dolphin : User/GC/{USA,EUR,JAP}/IPL.bin",
        emulator_notes: "Optionnel pour Dolphin (émulation HLE intégrée), mais active le menu GameCube original, l'animation d'intro et améliore certains jeux.",
        slots: &[
            BiosSlotDef {
                slot_id: "gc_ipl_eur",
                label: "GameCube IPL (Europe)",
                expected_filename: "EUR/IPL.bin",
                kind: "bios",
                region: "EU",
                languages: "EN,FR,DE,ES,IT",
                required: false,
                expected_size: Some(2_097_152),
                known_md5s: &[
                    "db925741566a22db8426f3777b39821e",
                    "7415249386b727c8588f850a7c772f1c",
                ],
            },
            BiosSlotDef {
                slot_id: "gc_ipl_usa",
                label: "GameCube IPL (USA)",
                expected_filename: "USA/IPL.bin",
                kind: "bios",
                region: "US",
                languages: "EN",
                required: false,
                expected_size: Some(2_097_152),
                known_md5s: &[
                    "68704c0e06a2f158833e47f05c83c548",
                    "0c35822a2a0b4a21c7c17025b03e6b21",
                ],
            },
            BiosSlotDef {
                slot_id: "gc_ipl_jap",
                label: "GameCube IPL (Japon)",
                expected_filename: "JAP/IPL.bin",
                kind: "bios",
                region: "JP",
                languages: "JA",
                required: false,
                expected_size: Some(2_097_152),
                known_md5s: &[
                    "fa7e59d8d3540a9c00f06a997574c04a",
                    "fc924a7c879b661abc37cec4f018fdf3",
                ],
            },
        ],
    },
    // Famicom Disk System
    BiosSystemDef {
        system_id: "fds",
        deployment_path: "ES-DE / RetroArch : bios/disksys.rom (Mesen, FCEUmm, Nestopia)",
        emulator_notes: "Requis par tous les émulateurs NES/FDS pour charger les images disquettes Famicom Disk System (.fds).",
        slots: &[BiosSlotDef {
            slot_id: "fds_disksys",
            label: "FDS BIOS (disksys.rom)",
            expected_filename: "disksys.rom",
            kind: "bios",
            region: "JP",
            languages: "JA",
            required: true,
            expected_size: Some(8_192),
            known_md5s: &["ca30b50f880eb660a320674ed365ef7a"],
        }],
    },
    // Sega CD / Mega-CD
    BiosSystemDef {
        system_id: "segacd",
        deployment_path: "ES-DE / RetroArch : bios/ (Genesis Plus GX, PicoDrive)",
        emulator_notes: "Un BIOS par région est nécessaire pour lancer les jeux US, EU (Mega-CD) et JP. Genesis Plus GX attend les noms exacts bios_CD_U/E/J.bin.",
        slots: &[
            BiosSlotDef {
                slot_id: "segacd_us",
                label: "Sega CD BIOS (USA)",
                expected_filename: "bios_CD_U.bin",
                kind: "bios",
                region: "US",
                languages: "EN",
                required: true,
                expected_size: Some(131_072),
                known_md5s: &[
                    "2efd74e3232ff260e371b99f84024f7f",
                    "854b9150240a198070150e4566ae1290",
                ],
            },
            BiosSlotDef {
                slot_id: "segacd_eu",
                label: "Mega-CD BIOS (Europe)",
                expected_filename: "bios_CD_E.bin",
                kind: "bios",
                region: "EU",
                languages: "EN",
                required: false,
                expected_size: Some(131_072),
                known_md5s: &["e66fa1dc5820d254611fdcdba0662372"],
            },
            BiosSlotDef {
                slot_id: "segacd_jp",
                label: "Mega-CD BIOS (Japon)",
                expected_filename: "bios_CD_J.bin",
                kind: "bios",
                region: "JP",
                languages: "JA",
                required: false,
                expected_size: Some(131_072),
                known_md5s: &[
                    "278a9397d192149e84e820ac621a8edd",
                    "bdeb4c47da613946d422d97d98b21cda",
                ],
            },
        ],
    },
    // Sega Saturn
    BiosSystemDef {
        system_id: "saturn",
        deployment_path: "ES-DE / RetroArch : bios/ (Beetle Saturn, Kronos, YabaSanshiro)",
        emulator_notes: "Beetle Saturn utilise sega_101.bin pour les jeux japonais et mpr-17933.bin pour les jeux américains et européens.",
        slots: &[
            BiosSlotDef {
                slot_id: "saturn_us_eu",
                label: "Saturn BIOS (USA / Europe)",
                expected_filename: "mpr-17933.bin",
                kind: "bios",
                region: "WORLD",
                languages: "EN,FR,DE,ES,IT",
                required: true,
                expected_size: Some(524_288),
                known_md5s: &["3240872c70984b6cbfda1586cab68dbe"],
            },
            BiosSlotDef {
                slot_id: "saturn_jp",
                label: "Saturn BIOS (Japon)",
                expected_filename: "sega_101.bin",
                kind: "bios",
                region: "JP",
                languages: "JA",
                required: false,
                expected_size: Some(524_288),
                known_md5s: &["85ec9ca47d8f6807718151cbcca8b964"],
            },
        ],
    },
    // Sega Dreamcast
    BiosSystemDef {
        system_id: "dreamcast",
        deployment_path: "ES-DE / RetroArch : bios/dc/ (Flycast)",
        emulator_notes: "Flycast intègre un BIOS HLE, mais dc_boot.bin (2 Mo) et dc_flash.bin (128 Ko) assurent une compatibilité optimale et le menu original.",
        slots: &[
            BiosSlotDef {
                slot_id: "dc_boot",
                label: "Dreamcast Boot BIOS",
                expected_filename: "dc_boot.bin",
                kind: "bios",
                region: "WORLD",
                languages: "MULTI",
                required: true,
                expected_size: Some(2_097_152),
                known_md5s: &["e10c53c2f8b90bab96ead2d368858623"],
            },
            BiosSlotDef {
                slot_id: "dc_flash",
                label: "Dreamcast Flash ROM",
                expected_filename: "dc_flash.bin",
                kind: "bios",
                region: "WORLD",
                languages: "MULTI",
                required: false,
                expected_size: Some(131_072),
                known_md5s: &["0a93f7940c455905bea6e392dfde92a4"],
            },
        ],
    },
    // PC Engine CD
    BiosSystemDef {
        system_id: "pcenginecd",
        deployment_path: "ES-DE / RetroArch : bios/ (Beetle PCE, Beetle PCE Fast)",
        emulator_notes: "syscard3.pce (Super CD-ROM² System v3.0) est indispensable pour la majorité des jeux PC Engine CD / TurboGrafx-CD.",
        slots: &[
            BiosSlotDef {
                slot_id: "pcecd_syscard3",
                label: "Super CD-ROM² System v3.0",
                expected_filename: "syscard3.pce",
                kind: "bios",
                region: "WORLD",
                languages: "JA,EN",
                required: true,
                expected_size: Some(262_144),
                known_md5s: &[
                    "38179df8f4ac870017db21ebcbf53114",
                    "ff1a674273fe3540ccef576376407d1d",
                ],
            },
            BiosSlotDef {
                slot_id: "pcecd_syscard2",
                label: "CD-ROM² System v2.0",
                expected_filename: "syscard2.pce",
                kind: "bios",
                region: "JP",
                languages: "JA",
                required: false,
                expected_size: Some(262_144),
                known_md5s: &["3cdd6614a918616bfc41c862e889dd79"],
            },
            BiosSlotDef {
                slot_id: "pcecd_gexpress",
                label: "Games Express CD Card",
                expected_filename: "gexpress.pce",
                kind: "bios",
                region: "JP",
                languages: "JA",
                required: false,
                expected_size: Some(32_768),
                known_md5s: &["6d2cb14fc3e1f65ceb135633d1694122"],
            },
        ],
    },
    // SNK Neo Geo
    BiosSystemDef {
        system_id: "neogeo",
        deployment_path: "ES-DE / RetroArch : bios/neogeo.zip et roms/neogeo/neogeo.zip (FBNeo, MAME)",
        emulator_notes: "Archive neogeo.zip contenant les BIOS MVS/AES/UniBIOS. À conserver compressée en .zip.",
        slots: &[BiosSlotDef {
            slot_id: "neogeo_zip",
            label: "Neo Geo BIOS Pack (MVS/AES/UniBIOS)",
            expected_filename: "neogeo.zip",
            kind: "bios",
            region: "WORLD",
            languages: "MULTI",
            required: true,
            expected_size: None,
            known_md5s: &[],
        }],
    },
    // Atari Lynx
    BiosSystemDef {
        system_id: "atarilynx",
        deployment_path: "ES-DE / RetroArch : bios/lynxboot.img (Handy, Beetle Lynx)",
        emulator_notes: "Requis pour lancer les ROMs Atari Lynx avec Handy et Beetle Lynx (512 octets exacts).",
        slots: &[BiosSlotDef {
            slot_id: "lynx_boot",
            label: "Atari Lynx Boot ROM",
            expected_filename: "lynxboot.img",
            kind: "bios",
            region: "WORLD",
            languages: "EN",
            required: true,
            expected_size: Some(512),
            known_md5s: &["fcd403db69f54290b51035d82f835e7b"],
        }],
    },
    // Commodore Amiga
    BiosSystemDef {
        system_id: "amiga",
        deployment_path: "ES-DE / RetroArch : bios/ (PUAE, FS-UAE)",
        emulator_notes: "Les ROMs Kickstart sont indispensables pour PUAE : KS 1.3 (Amiga 500 / .adf) et KS 3.1 (Amiga 600/1200 / WHDLoad .lha).",
        slots: &[
            BiosSlotDef {
                slot_id: "amiga_ks13",
                label: "Kickstart 1.3 (Amiga 500)",
                expected_filename: "kick34005.A500",
                kind: "bios",
                region: "WORLD",
                languages: "EN",
                required: true,
                expected_size: Some(262_144),
                known_md5s: &["82a21c1890cae844b3df741f2762d48d"],
            },
            BiosSlotDef {
                slot_id: "amiga_ks31_a600",
                label: "Kickstart 3.1 (Amiga 600)",
                expected_filename: "kick40063.A600",
                kind: "bios",
                region: "WORLD",
                languages: "EN",
                required: false,
                expected_size: Some(524_288),
                known_md5s: &["e40a5dfb3d017ba8779faba30cbd1c8e"],
            },
            BiosSlotDef {
                slot_id: "amiga_ks31_a1200",
                label: "Kickstart 3.1 (Amiga 1200)",
                expected_filename: "kick40068.A1200",
                kind: "bios",
                region: "WORLD",
                languages: "EN",
                required: true,
                expected_size: Some(524_288),
                known_md5s: &["646773759326fbac3b2311fd8c8793ee"],
            },
        ],
    },
    // MSX
    BiosSystemDef {
        system_id: "msx",
        deployment_path: "ES-DE / RetroArch : bios/ (blueMSX, fMSX)",
        emulator_notes: "ROMs système MSX / MSX2 / MSX2+ nécessaires pour fMSX et blueMSX.",
        slots: &[
            BiosSlotDef {
                slot_id: "msx_rom",
                label: "MSX1 BIOS (MSX.ROM)",
                expected_filename: "MSX.ROM",
                kind: "bios",
                region: "WORLD",
                languages: "EN",
                required: true,
                expected_size: Some(32_768),
                known_md5s: &["aa95aea2563cd5ec0a0919b44cc17d47"],
            },
            BiosSlotDef {
                slot_id: "msx2_rom",
                label: "MSX2 BIOS (MSX2.ROM)",
                expected_filename: "MSX2.ROM",
                kind: "bios",
                region: "WORLD",
                languages: "EN",
                required: false,
                expected_size: Some(32_768),
                known_md5s: &["ec3a01c91f24fbddcbcab0ad301bc9ef"],
            },
            BiosSlotDef {
                slot_id: "msx2ext_rom",
                label: "MSX2 ExtROM (MSX2EXT.ROM)",
                expected_filename: "MSX2EXT.ROM",
                kind: "bios",
                region: "WORLD",
                languages: "EN",
                required: false,
                expected_size: Some(16_384),
                known_md5s: &["2183c2aff17cf4297bdb496de78c2e8a"],
            },
            BiosSlotDef {
                slot_id: "msx2p_rom",
                label: "MSX2+ BIOS (MSX2P.ROM)",
                expected_filename: "MSX2P.ROM",
                kind: "bios",
                region: "JP",
                languages: "JA,EN",
                required: false,
                expected_size: Some(32_768),
                known_md5s: &["847cc025ffae665487940ff2639540e5"],
            },
            BiosSlotDef {
                slot_id: "msx2pext_rom",
                label: "MSX2+ ExtROM (MSX2PEXT.ROM)",
                expected_filename: "MSX2PEXT.ROM",
                kind: "bios",
                region: "JP",
                languages: "JA,EN",
                required: false,
                expected_size: Some(16_384),
                known_md5s: &["7c8243c71d8f143b2531f01afa6a05dc"],
            },
        ],
    },
    // Microsoft Xbox
    BiosSystemDef {
        system_id: "xbox",
        deployment_path: "xemu : Paramètres → Système (MCPX Boot ROM, Flash BIOS, Image HDD)",
        emulator_notes: "xemu requiert le MCPX Boot ROM (512 o), un BIOS Flash (ex. Complex_4627v1.03.bin, 256 Ko ou 1 Mo) et une image disque dur préformatée (.qcow2).",
        slots: &[
            BiosSlotDef {
                slot_id: "xbox_mcpx",
                label: "MCPX Boot ROM (mcpx_1.0.bin)",
                expected_filename: "mcpx_1.0.bin",
                kind: "bios",
                region: "WORLD",
                languages: "EN",
                required: true,
                expected_size: Some(512),
                known_md5s: &["d49c52a4102f6df7bcf8d0617ac475ed"],
            },
            BiosSlotDef {
                slot_id: "xbox_bios",
                label: "Flash BIOS (Complex 4627 / 256 Ko–1 Mo)",
                expected_filename: "Complex_4627v1.03.bin",
                kind: "bios",
                region: "WORLD",
                languages: "EN",
                required: true,
                expected_size: Some(262_144),
                known_md5s: &["ec00e31e746de2473acfe7903c5a4cb7"],
            },
            BiosSlotDef {
                slot_id: "xbox_hdd",
                label: "Image HDD Xbox (.qcow2)",
                expected_filename: "xbox_hdd.qcow2",
                kind: "firmware",
                region: "WORLD",
                languages: "MULTI",
                required: false,
                expected_size: None,
                known_md5s: &[],
            },
        ],
    },
];

pub const KNOWN_MD5_DB: &[KnownMd5Meta] = &[
    // PS1
    KnownMd5Meta { md5: "490f666e1afb15b7362b406ed1cea246", system_id: "psx", slot_id: "psx_scph5501", name: "PlayStation SCPH-5501 BIOS", version: "v3.0 (1996-11-18)", region: "US", languages: "EN" },
    KnownMd5Meta { md5: "32736f17079d0b2b7024407c39bd3050", system_id: "psx", slot_id: "psx_scph5502", name: "PlayStation SCPH-5502 BIOS", version: "v3.0 (1997-01-06)", region: "EU", languages: "EN,FR,DE,ES,IT" },
    KnownMd5Meta { md5: "8dd7d5296a650fac7319bce665a6a53c", system_id: "psx", slot_id: "psx_scph5500", name: "PlayStation SCPH-5500 BIOS", version: "v3.0 (1996-09-09)", region: "JP", languages: "JA" },
    KnownMd5Meta { md5: "924e392ed05558ffdb115408c263dccf", system_id: "psx", slot_id: "psx_scph1001", name: "PlayStation SCPH-1001 BIOS", version: "v2.2 (1995-12-04)", region: "US", languages: "EN" },
    KnownMd5Meta { md5: "c53ca5908936d412331790f4426c6c33", system_id: "psx", slot_id: "psx_psxonpsp660", name: "PlayStation PSP 6.60 BIOS", version: "v6.60", region: "WORLD", languages: "MULTI" },
    // PS2
    KnownMd5Meta { md5: "5302410d752400720092a35733771c6b", system_id: "ps2", slot_id: "ps2_eu", name: "PlayStation 2 SCPH-39004 BIOS", version: "v1.60", region: "EU", languages: "EN,FR,DE,ES,IT,NL,PT" },
    KnownMd5Meta { md5: "74679425251346b922c997367231a210", system_id: "ps2", slot_id: "ps2_eu", name: "PlayStation 2 SCPH-70004 BIOS", version: "v2.00", region: "EU", languages: "EN,FR,DE,ES,IT,NL,PT" },
    KnownMd5Meta { md5: "1273024189166a656a122e66a9a65392", system_id: "ps2", slot_id: "ps2_eu", name: "PlayStation 2 SCPH-77004 BIOS", version: "v2.20", region: "EU", languages: "EN,FR,DE,ES,IT,NL,PT" },
    KnownMd5Meta { md5: "3974c25e1e9e607314517545a1e6c5c2", system_id: "ps2", slot_id: "ps2_eu", name: "PlayStation 2 SCPH-90004 BIOS", version: "v2.30", region: "EU", languages: "EN,FR,DE,ES,IT,NL,PT" },
    KnownMd5Meta { md5: "d5ce2c7d119f563ce04bc04dbc3a323e", system_id: "ps2", slot_id: "ps2_us", name: "PlayStation 2 SCPH-39001 BIOS", version: "v1.60", region: "US", languages: "EN,ES,FR" },
    KnownMd5Meta { md5: "28922c703cc7d2cf856f177f2985b3a9", system_id: "ps2", slot_id: "ps2_us", name: "PlayStation 2 SCPH-70012 BIOS", version: "v2.00", region: "US", languages: "EN,ES,FR" },
    KnownMd5Meta { md5: "39e74a5c14d3d5646f76a96f5d54c864", system_id: "ps2", slot_id: "ps2_us", name: "PlayStation 2 SCPH-77001 BIOS", version: "v2.20", region: "US", languages: "EN,ES,FR" },
    KnownMd5Meta { md5: "2a53c90f453129a97754e79460e37401", system_id: "ps2", slot_id: "ps2_jp", name: "PlayStation 2 SCPH-10000 BIOS", version: "v1.00", region: "JP", languages: "JA" },
    KnownMd5Meta { md5: "e9b2d307232346634137b29c7651153b", system_id: "ps2", slot_id: "ps2_jp", name: "PlayStation 2 SCPH-39000 BIOS", version: "v1.60", region: "JP", languages: "JA" },
    KnownMd5Meta { md5: "210b3a4b3214552699234b46750298b2", system_id: "ps2", slot_id: "ps2_jp", name: "PlayStation 2 SCPH-70000 BIOS", version: "v2.00", region: "JP", languages: "JA" },
    // GBA / NDS / 3DS / GC / FDS
    KnownMd5Meta { md5: "a860e8c0b6d573d191e4ec7db1b1e4f6", system_id: "gba", slot_id: "gba_bios", name: "Game Boy Advance Official BIOS", version: "v1.0", region: "WORLD", languages: "MULTI" },
    KnownMd5Meta { md5: "df692a80a5b1bc90728bc3dfc76cd948", system_id: "nds", slot_id: "nds_bios7", name: "Nintendo DS ARM7 BIOS", version: "v1.0", region: "WORLD", languages: "MULTI" },
    KnownMd5Meta { md5: "a392174eb3e572fed6447e956bde4b25", system_id: "nds", slot_id: "nds_bios9", name: "Nintendo DS ARM9 BIOS", version: "v1.0", region: "WORLD", languages: "MULTI" },
    KnownMd5Meta { md5: "145eaef5bd3037cbc247c213bb3da1b3", system_id: "nds", slot_id: "nds_firmware", name: "Nintendo DS Firmware", version: "NDS-v1", region: "WORLD", languages: "MULTI" },
    KnownMd5Meta { md5: "e45033d9b0fa6b0de071292bba7c9d13", system_id: "nds", slot_id: "nds_firmware", name: "Nintendo DS Lite Firmware", version: "NDS-Lite", region: "WORLD", languages: "MULTI" },
    KnownMd5Meta { md5: "d8941c3c5522f2b367d2d96d0f3e6022", system_id: "n3ds", slot_id: "n3ds_boot9", name: "Nintendo 3DS ARM9 BootROM", version: "v1.0", region: "WORLD", languages: "MULTI" },
    KnownMd5Meta { md5: "db925741566a22db8426f3777b39821e", system_id: "gc", slot_id: "gc_ipl_eur", name: "GameCube IPL (Europe Rev 1.0)", version: "v1.0", region: "EU", languages: "EN,FR,DE,ES,IT" },
    KnownMd5Meta { md5: "7415249386b727c8588f850a7c772f1c", system_id: "gc", slot_id: "gc_ipl_eur", name: "GameCube IPL (Europe Rev 1.1)", version: "v1.1", region: "EU", languages: "EN,FR,DE,ES,IT" },
    KnownMd5Meta { md5: "68704c0e06a2f158833e47f05c83c548", system_id: "gc", slot_id: "gc_ipl_usa", name: "GameCube IPL (USA Rev 1.0)", version: "v1.0", region: "US", languages: "EN" },
    KnownMd5Meta { md5: "0c35822a2a0b4a21c7c17025b03e6b21", system_id: "gc", slot_id: "gc_ipl_usa", name: "GameCube IPL (USA Rev 1.1)", version: "v1.1", region: "US", languages: "EN" },
    KnownMd5Meta { md5: "fa7e59d8d3540a9c00f06a997574c04a", system_id: "gc", slot_id: "gc_ipl_jap", name: "GameCube IPL (Japon Rev 1.0)", version: "v1.0", region: "JP", languages: "JA" },
    KnownMd5Meta { md5: "fc924a7c879b661abc37cec4f018fdf3", system_id: "gc", slot_id: "gc_ipl_jap", name: "GameCube IPL (Japon Rev 1.1)", version: "v1.1", region: "JP", languages: "JA" },
    KnownMd5Meta { md5: "ca30b50f880eb660a320674ed365ef7a", system_id: "fds", slot_id: "fds_disksys", name: "Famicom Disk System BIOS", version: "Rev 1.0", region: "JP", languages: "JA" },
    // Sega
    KnownMd5Meta { md5: "2efd74e3232ff260e371b99f84024f7f", system_id: "segacd", slot_id: "segacd_us", name: "Sega CD Model 1 BIOS (USA)", version: "v1.10", region: "US", languages: "EN" },
    KnownMd5Meta { md5: "854b9150240a198070150e4566ae1290", system_id: "segacd", slot_id: "segacd_us", name: "Sega CD Model 2 BIOS (USA)", version: "v2.00", region: "US", languages: "EN" },
    KnownMd5Meta { md5: "e66fa1dc5820d254611fdcdba0662372", system_id: "segacd", slot_id: "segacd_eu", name: "Mega-CD Model 1 BIOS (Europe)", version: "v1.00", region: "EU", languages: "EN" },
    KnownMd5Meta { md5: "278a9397d192149e84e820ac621a8edd", system_id: "segacd", slot_id: "segacd_jp", name: "Mega-CD Model 1 BIOS (Japon)", version: "v1.00", region: "JP", languages: "JA" },
    KnownMd5Meta { md5: "bdeb4c47da613946d422d97d98b21cda", system_id: "segacd", slot_id: "segacd_jp", name: "Mega-CD Model 2 BIOS (Japon)", version: "v2.00", region: "JP", languages: "JA" },
    KnownMd5Meta { md5: "3240872c70984b6cbfda1586cab68dbe", system_id: "saturn", slot_id: "saturn_us_eu", name: "Sega Saturn BIOS (USA/Europe)", version: "v1.01a", region: "WORLD", languages: "EN,FR,DE,ES,IT" },
    KnownMd5Meta { md5: "85ec9ca47d8f6807718151cbcca8b964", system_id: "saturn", slot_id: "saturn_jp", name: "Sega Saturn BIOS (Japon)", version: "v1.01", region: "JP", languages: "JA" },
    KnownMd5Meta { md5: "e10c53c2f8b90bab96ead2d368858623", system_id: "dreamcast", slot_id: "dc_boot", name: "Sega Dreamcast Boot BIOS", version: "v1.01d", region: "WORLD", languages: "MULTI" },
    KnownMd5Meta { md5: "0a93f7940c455905bea6e392dfde92a4", system_id: "dreamcast", slot_id: "dc_flash", name: "Sega Dreamcast Flash ROM", version: "v1.0", region: "WORLD", languages: "MULTI" },
    // PCE-CD / Lynx / Amiga / MSX / Xbox
    KnownMd5Meta { md5: "38179df8f4ac870017db21ebcbf53114", system_id: "pcenginecd", slot_id: "pcecd_syscard3", name: "Super CD-ROM² System v3.0 (JP)", version: "v3.0", region: "JP", languages: "JA" },
    KnownMd5Meta { md5: "ff1a674273fe3540ccef576376407d1d", system_id: "pcenginecd", slot_id: "pcecd_syscard3", name: "TurboGrafx-CD Super System v3.0 (US)", version: "v3.0", region: "US", languages: "EN" },
    KnownMd5Meta { md5: "3cdd6614a918616bfc41c862e889dd79", system_id: "pcenginecd", slot_id: "pcecd_syscard2", name: "CD-ROM² System v2.0", version: "v2.0", region: "JP", languages: "JA" },
    KnownMd5Meta { md5: "6d2cb14fc3e1f65ceb135633d1694122", system_id: "pcenginecd", slot_id: "pcecd_gexpress", name: "Games Express CD Card", version: "v1.0", region: "JP", languages: "JA" },
    KnownMd5Meta { md5: "fcd403db69f54290b51035d82f835e7b", system_id: "atarilynx", slot_id: "lynx_boot", name: "Atari Lynx Boot ROM", version: "v1.0", region: "WORLD", languages: "EN" },
    KnownMd5Meta { md5: "82a21c1890cae844b3df741f2762d48d", system_id: "amiga", slot_id: "amiga_ks13", name: "Amiga Kickstart 1.3 (Rev 34.5)", version: "KS 1.3 (34.005)", region: "WORLD", languages: "EN" },
    KnownMd5Meta { md5: "e40a5dfb3d017ba8779faba30cbd1c8e", system_id: "amiga", slot_id: "amiga_ks31_a600", name: "Amiga Kickstart 3.1 A600 (Rev 40.63)", version: "KS 3.1 (40.063)", region: "WORLD", languages: "EN" },
    KnownMd5Meta { md5: "646773759326fbac3b2311fd8c8793ee", system_id: "amiga", slot_id: "amiga_ks31_a1200", name: "Amiga Kickstart 3.1 A1200 (Rev 40.68)", version: "KS 3.1 (40.068)", region: "WORLD", languages: "EN" },
    KnownMd5Meta { md5: "aa95aea2563cd5ec0a0919b44cc17d47", system_id: "msx", slot_id: "msx_rom", name: "MSX1 System BIOS", version: "MSX1", region: "WORLD", languages: "EN" },
    KnownMd5Meta { md5: "ec3a01c91f24fbddcbcab0ad301bc9ef", system_id: "msx", slot_id: "msx2_rom", name: "MSX2 System BIOS", version: "MSX2", region: "WORLD", languages: "EN" },
    KnownMd5Meta { md5: "2183c2aff17cf4297bdb496de78c2e8a", system_id: "msx", slot_id: "msx2ext_rom", name: "MSX2 Extended ROM", version: "MSX2 Ext", region: "WORLD", languages: "EN" },
    KnownMd5Meta { md5: "847cc025ffae665487940ff2639540e5", system_id: "msx", slot_id: "msx2p_rom", name: "MSX2+ System BIOS", version: "MSX2+", region: "JP", languages: "JA,EN" },
    KnownMd5Meta { md5: "7c8243c71d8f143b2531f01afa6a05dc", system_id: "msx", slot_id: "msx2pext_rom", name: "MSX2+ Extended ROM", version: "MSX2+ Ext", region: "JP", languages: "JA,EN" },
    KnownMd5Meta { md5: "d49c52a4102f6df7bcf8d0617ac475ed", system_id: "xbox", slot_id: "xbox_mcpx", name: "Xbox MCPX 1.0 Boot ROM", version: "v1.0", region: "WORLD", languages: "EN" },
    KnownMd5Meta { md5: "ec00e31e746de2473acfe7903c5a4cb7", system_id: "xbox", slot_id: "xbox_bios", name: "Xbox Complex 4627 v1.03 BIOS", version: "v4627.103", region: "WORLD", languages: "EN" },
];

pub fn find_bios_system(system_id: &str) -> Option<&'static BiosSystemDef> {
    BIOS_CATALOG
        .iter()
        .find(|s| s.system_id.eq_ignore_ascii_case(system_id))
}

pub fn find_bios_slot(system_id: &str, slot_id: &str) -> Option<(&'static BiosSystemDef, &'static BiosSlotDef)> {
    let sys = find_bios_system(system_id)?;
    let slot = sys
        .slots
        .iter()
        .find(|sl| sl.slot_id.eq_ignore_ascii_case(slot_id))?;
    Some((sys, slot))
}

pub fn lookup_known_md5(md5_hex: &str) -> Option<&'static KnownMd5Meta> {
    let lower = md5_hex.trim().to_ascii_lowercase();
    KNOWN_MD5_DB.iter().find(|m| m.md5 == lower)
}

// ============================================================================
// 2. Binary & Content Inspectors + Streaming Hasher
// ============================================================================

#[derive(Debug, Clone)]
pub struct FileHashes {
    pub file_size: u64,
    pub md5: String,
    pub sha1: String,
    pub crc32: String,
}

pub fn compute_hashes_streaming(path: &Path) -> std::io::Result<FileHashes> {
    let mut file = File::open(path)?;
    let mut md5_hasher = Md5::new();
    let mut sha1_hasher = Sha1::new();
    let mut crc_hasher = Crc32Hasher::new();
    let mut buf = vec![0u8; 512 * 1024];
    let mut total = 0u64;

    loop {
        let n = file.read(&mut buf)?;
        if n == 0 {
            break;
        }
        let slice = &buf[..n];
        md5_hasher.update(slice);
        sha1_hasher.update(slice);
        crc_hasher.update(slice);
        total += n as u64;
    }

    Ok(FileHashes {
        file_size: total,
        md5: hex::encode(md5_hasher.finalize()),
        sha1: hex::encode(sha1_hasher.finalize()),
        crc32: format!("{:08X}", crc_hasher.finalize()),
    })
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Ps2RomverInfo {
    pub raw: String,
    pub version: String,    // e.g. "v2.00"
    pub region: String,     // "EU" | "US" | "JP" | "CN" | "ASIA"
    pub slot_id: String,    // "ps2_eu" | "ps2_us" | "ps2_jp"
    pub date: String,       // e.g. "2004-06-14"
    pub languages: String,  // e.g. "EN,FR,DE,ES,IT,NL,PT"
}

fn parse_romver_slice(slice: &[u8]) -> Option<Ps2RomverInfo> {
    if slice.len() < 14 {
        return None;
    }
    let s = std::str::from_utf8(&slice[..14]).ok()?;
    let b = s.as_bytes();
    // Pattern: DDDD [AEJCH] [CD] YYYYMMDD
    if !b[0..4].iter().all(|c| c.is_ascii_digit()) {
        return None;
    }
    let region_ch = b[4] as char;
    let (region, slot_id, languages) = match region_ch {
        'E' => ("EU", "ps2_eu", "EN,FR,DE,ES,IT,NL,PT"),
        'A' => ("US", "ps2_us", "EN,ES,FR"),
        'J' => ("JP", "ps2_jp", "JA"),
        'C' => ("CN", "ps2_jp", "ZH,EN"),
        'H' => ("ASIA", "ps2_jp", "EN,ZH,JA"),
        _ => return None,
    };
    if b[5] != b'C' && b[5] != b'D' {
        return None;
    }
    if !b[6..14].iter().all(|c| c.is_ascii_digit()) {
        return None;
    }
    let year: u16 = s[6..10].parse().ok()?;
    let month: u8 = s[10..12].parse().ok()?;
    let day: u8 = s[12..14].parse().ok()?;
    if !(1998..=2015).contains(&year) || !(1..=12).contains(&month) || !(1..=31).contains(&day) {
        return None;
    }
    let major: u16 = s[0..2].parse().ok()?;
    let minor = &s[2..4];
    Some(Ps2RomverInfo {
        raw: s.to_string(),
        version: format!("v{}.{}", major, minor),
        region: region.to_string(),
        slot_id: slot_id.to_string(),
        date: format!("{:04}-{:02}-{:02}", year, month, day),
        languages: languages.to_string(),
    })
}

/// Inspect raw bytes (or a PS2 4 MiB BIOS dump) for a valid PS2 ROMVER string.
pub fn inspect_ps2_romver_bytes(data: &[u8]) -> Option<Ps2RomverInfo> {
    if data.len() < 14 {
        return None;
    }
    // 1. Fast path: look for explicit "ROMVER" tag nearby
    if let Some(pos) = data.windows(6).position(|w| w == b"ROMVER") {
        let search_start = pos.saturating_sub(64);
        let search_end = (pos + 128).min(data.len());
        let window = &data[search_start..search_end];
        for i in 0..=window.len().saturating_sub(14) {
            if let Some(info) = parse_romver_slice(&window[i..]) {
                return Some(info);
            }
        }
    }
    // 2. General scan for DDDD[AEJCH][CD]YYYYMMDD
    for i in 0..=data.len().saturating_sub(14) {
        let c = data[i];
        if c == b'0' || c == b'1' || c == b'2' {
            if let Some(info) = parse_romver_slice(&data[i..]) {
                return Some(info);
            }
        }
    }
    None
}

pub fn inspect_ps2_romver_file(path: &Path) -> Option<Ps2RomverInfo> {
    let meta = fs::metadata(path).ok()?;
    if meta.len() > 8 * 1024 * 1024 {
        return None;
    }
    let bytes = fs::read(path).ok()?;
    inspect_ps2_romver_bytes(&bytes)
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct SwitchKeysInfo {
    pub is_prod_keys: bool,
    pub key_count: usize,
    pub highest_master_key: Option<u8>,
    pub hos_generation: Option<String>,
    pub summary: String,
}

fn master_key_to_hos(mk: u8) -> String {
    match mk {
        0x00 => "HOS 1.0–2.x".to_string(),
        0x01 => "HOS 3.0.0".to_string(),
        0x02 => "HOS 3.0.1–3.0.2".to_string(),
        0x03 => "HOS 4.x".to_string(),
        0x04 => "HOS 5.x".to_string(),
        0x05 => "HOS 6.0–6.1".to_string(),
        0x06 => "HOS 6.2".to_string(),
        0x07 => "HOS 7.x–8.0".to_string(),
        0x08 => "HOS 8.1".to_string(),
        0x09 => "HOS 9.0".to_string(),
        0x0a => "HOS 9.1–12.0".to_string(),
        0x0b => "HOS 12.1+".to_string(),
        0x0c => "HOS 13.x+".to_string(),
        0x0d => "HOS 14.x+".to_string(),
        0x0e => "HOS 15.x+".to_string(),
        0x0f => "HOS 16.x+".to_string(),
        0x10 => "HOS 17.x+".to_string(),
        0x11 => "HOS 18.x+".to_string(),
        0x12 => "HOS 19.x+".to_string(),
        0x13 => "HOS 20.x+".to_string(),
        other => format!("HOS {}+", other + 1),
    }
}

/// Inspect Switch `prod.keys` or `title.keys` text content WITHOUT ever returning secret key values.
pub fn inspect_switch_keys_text(text: &str, filename_hint: &str) -> Option<SwitchKeysInfo> {
    let mut key_count = 0usize;
    let mut highest_mk: Option<u8> = None;
    let mut has_prod_markers = false;
    let mut looks_like_title_keys = 0usize;

    for raw_line in text.lines() {
        let line = raw_line.trim();
        if line.is_empty() || line.starts_with('#') || line.starts_with(';') {
            continue;
        }
        let Some((lhs, rhs)) = line.split_once('=') else {
            continue;
        };
        let key_name = lhs.trim();
        let val = rhs.trim();
        if key_name.is_empty() || val.len() < 16 || val.len() % 2 != 0 {
            continue;
        }
        if !val.bytes().all(|b| b.is_ascii_hexdigit()) {
            continue;
        }
        key_count += 1;

        let lower_name = key_name.to_ascii_lowercase();
        if let Some(suffix) = lower_name.strip_prefix("master_key_") {
            has_prod_markers = true;
            if let Ok(mk) = u8::from_str_radix(suffix, 16) {
                highest_mk = Some(highest_mk.map_or(mk, |cur| cur.max(mk)));
            }
        } else if lower_name == "header_key"
            || lower_name.starts_with("key_area_key_")
            || lower_name.starts_with("titlekek_")
            || lower_name.starts_with("package1_key_")
            || lower_name.starts_with("package2_key_")
        {
            has_prod_markers = true;
        } else if key_name.len() == 32 && key_name.bytes().all(|b| b.is_ascii_hexdigit()) {
            looks_like_title_keys += 1;
        }
    }

    if key_count == 0 {
        return None;
    }

    let hint_lower = filename_hint.to_ascii_lowercase();
    let is_prod_keys = if has_prod_markers {
        true
    } else if hint_lower.contains("title") || looks_like_title_keys > 0 {
        false
    } else {
        !hint_lower.contains("title")
    };

    let hos_generation = highest_mk.map(master_key_to_hos);
    let summary = if is_prod_keys {
        if let (Some(mk), Some(ref hos)) = (highest_mk, &hos_generation) {
            format!("{} clés • master_key_{:02x} ({})", key_count, mk, hos)
        } else {
            format!("{} clés système", key_count)
        }
    } else {
        format!("{} clés de titres", key_count)
    };

    Some(SwitchKeysInfo {
        is_prod_keys,
        key_count,
        highest_master_key: highest_mk,
        hos_generation,
        summary,
    })
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct SwitchFirmwareInfo {
    pub nca_count: usize,
    pub total_entries: usize,
    pub detected_version: Option<String>,
    pub summary: String,
}

fn extract_semver_from_str(s: &str) -> Option<String> {
    let bytes = s.as_bytes();
    let len = bytes.len();
    let mut i = 0;
    while i < len {
        if bytes[i].is_ascii_digit() {
            let start = i;
            while i < len && bytes[i].is_ascii_digit() {
                i += 1;
            }
            if i < len && bytes[i] == b'.' && i - start <= 2 {
                let dot1 = i;
                i += 1;
                let m_start = i;
                while i < len && bytes[i].is_ascii_digit() {
                    i += 1;
                }
                if i > m_start && i - m_start <= 2 && i < len && bytes[i] == b'.' {
                    i += 1;
                    let p_start = i;
                    while i < len && bytes[i].is_ascii_digit() {
                        i += 1;
                    }
                    if i > p_start && i - p_start <= 2 {
                        let candidate = &s[start..i];
                        let major: u32 = s[start..dot1].parse().unwrap_or(0);
                        if (1..=30).contains(&major) {
                            return Some(candidate.to_string());
                        }
                    }
                }
            }
        } else {
            i += 1;
        }
    }
    None
}

pub fn inspect_switch_firmware_zip(path: &Path, filename: &str) -> Option<SwitchFirmwareInfo> {
    let file = File::open(path).ok()?;
    let mut archive = zip::ZipArchive::new(file).ok()?;
    let total_entries = archive.len();
    let mut nca_count = 0usize;
    let mut version = extract_semver_from_str(filename);

    for i in 0..total_entries {
        if let Ok(entry) = archive.by_index(i) {
            let name = entry.name();
            let lower = name.to_ascii_lowercase();
            if lower.ends_with(".nca") || lower.contains(".nca/") {
                nca_count += 1;
            }
            if version.is_none() {
                version = extract_semver_from_str(name);
            }
        }
    }

    if nca_count == 0 {
        return None;
    }

    let summary = match &version {
        Some(v) => format!("{} NCA • Firmware {}", nca_count, v),
        None => format!("{} fichiers NCA", nca_count),
    };

    Some(SwitchFirmwareInfo {
        nca_count,
        total_entries,
        detected_version: version,
        summary,
    })
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct SonyPupInfo {
    pub system_id: String, // "ps3" | "psvita"
    pub slot_id: String,   // "ps3_firmware" | "psvita_firmware" | "psvita_font"
    pub version_hint: Option<String>,
    pub package_version: u64,
    pub image_version: u64,
    pub summary: String,
}

/// Inspect PS3 / PS Vita `.PUP` binary header (`SCEUF`).
pub fn inspect_sony_pup_bytes(header: &[u8], filename: &str, file_size: u64) -> Option<SonyPupInfo> {
    if header.len() < 24 || &header[0..5] != b"SCEUF" {
        return None;
    }
    let lower = filename.to_ascii_lowercase();

    let (system_id, slot_id) = if lower.contains("psp2") || lower.contains("font") {
        ("psvita", "psvita_font")
    } else if lower.contains("psv") || lower.contains("vita") {
        ("psvita", "psvita_firmware")
    } else if lower.contains("ps3") || file_size >= 140 * 1024 * 1024 {
        ("ps3", "ps3_firmware")
    } else {
        ("psvita", "psvita_firmware")
    };

    let (package_version, image_version) = if system_id == "psvita" {
        (
            u64::from_le_bytes(header[8..16].try_into().ok()?),
            u64::from_le_bytes(header[16..24].try_into().ok()?),
        )
    } else {
        (
            u64::from_be_bytes(header[8..16].try_into().ok()?),
            u64::from_be_bytes(header[16..24].try_into().ok()?),
        )
    };

    let version_hint = extract_semver_from_str(filename).or_else(|| {
        if image_version > 0 && image_version < 10_000_000 {
            Some(format!("Build {}", image_version))
        } else if package_version > 0 {
            Some(format!("Pkg v{}", package_version))
        } else {
            None
        }
    });

    let summary = format!(
        "En-tête SCEUF valide • Pkg v{} • {:.1} Mo",
        package_version,
        file_size as f64 / (1024.0 * 1024.0)
    );

    Some(SonyPupInfo {
        system_id: system_id.to_string(),
        slot_id: slot_id.to_string(),
        version_hint,
        package_version,
        image_version,
        summary,
    })
}

pub fn inspect_sony_pup_file(path: &Path, filename: &str, file_size: u64) -> Option<SonyPupInfo> {
    let mut f = File::open(path).ok()?;
    let mut buf = [0u8; 64];
    let n = f.read(&mut buf).ok()?;
    inspect_sony_pup_bytes(&buf[..n], filename, file_size)
}

fn inspect_3ds_aes_keys(path: &Path) -> Option<(usize, String)> {
    let meta = fs::metadata(path).ok()?;
    if meta.len() > 2 * 1024 * 1024 {
        return None;
    }
    let text = fs::read_to_string(path).ok()?;
    let mut count = 0usize;
    for line in text.lines() {
        let l = line.trim();
        if l.is_empty() || l.starts_with('#') {
            continue;
        }
        if let Some((lhs, rhs)) = l.split_once('=') {
            let k = lhs.trim().to_ascii_lowercase();
            let v = rhs.trim();
            if (k.starts_with("slot0x") || k.contains("key"))
                && v.len() >= 16
                && v.bytes().all(|b| b.is_ascii_hexdigit())
            {
                count += 1;
            }
        }
    }
    if count > 0 {
        Some((count, format!("{} clés AES 3DS détectées", count)))
    } else {
        None
    }
}

fn inspect_amiga_kickstart(path: &Path) -> Option<(String, String)> {
    let mut f = File::open(path).ok()?;
    let mut buf = [0u8; 32];
    let n = f.read(&mut buf).ok()?;
    if n < 16 {
        return None;
    }
    if &buf[0..6] == b"AMIROM" {
        return Some((
            "Cloanto Encrypted".to_string(),
            "Signature AMIROM (Cloanto)".to_string(),
        ));
    }
    if (buf[0] == 0x11 && (buf[1] == 0x11 || buf[1] == 0x14)) && buf[2] == 0x4e && buf[3] == 0xf9 {
        let ver = u16::from_be_bytes([buf[12], buf[13]]);
        let rev = u16::from_be_bytes([buf[14], buf[15]]);
        if (30..=50).contains(&ver) {
            return Some((
                format!("Rev {}.{:03}", ver, rev),
                format!("En-tête Kickstart ROM v{}.{:03}", ver, rev),
            ));
        }
    }
    None
}

fn inspect_neogeo_zip(path: &Path) -> Option<(usize, String)> {
    let file = File::open(path).ok()?;
    let mut archive = zip::ZipArchive::new(file).ok()?;
    let mut bios_files = 0usize;
    let mut has_unibios = false;
    for i in 0..archive.len() {
        if let Ok(entry) = archive.by_index(i) {
            let lower = entry.name().to_ascii_lowercase();
            if lower.contains("uni-bios") || lower.contains("unibios") {
                has_unibios = true;
                bios_files += 1;
            } else if lower.ends_with(".sp1")
                || lower.ends_with(".sfix")
                || lower.ends_with(".lo")
                || lower.ends_with(".rom")
                || lower.ends_with(".bin")
            {
                bios_files += 1;
            }
        }
    }
    if bios_files == 0 {
        return None;
    }
    let info = if has_unibios {
        format!("{} fichiers BIOS • UniBIOS inclus", bios_files)
    } else {
        format!("{} fichiers BIOS MVS/AES", bios_files)
    };
    Some((bios_files, info))
}

// ============================================================================
// 3. Unified Auto-Identification Engine
// ============================================================================

#[derive(Debug, Clone)]
pub struct IdentifiedBios {
    pub system_id: String,
    pub slot_id: String,
    pub kind: String,
    pub detected_name: String,
    pub detected_version: Option<String>,
    pub detected_region: Option<String>,
    pub detected_languages: Option<String>,
    pub extra_info: Option<String>,
    pub verification_status: String, // "verified" | "unverified" | "warning"
}

fn match_slot_by_filename(filename: &str) -> Option<(&'static BiosSystemDef, &'static BiosSlotDef)> {
    let lower = filename.to_ascii_lowercase();
    let base = Path::new(&lower)
        .file_name()
        .and_then(|s| s.to_str())
        .unwrap_or(&lower);

    // Exact filename match against expected_filename (or its basename)
    for sys in BIOS_CATALOG {
        for slot in sys.slots {
            let exp_lower = slot.expected_filename.to_ascii_lowercase();
            let exp_base = Path::new(&exp_lower)
                .file_name()
                .and_then(|s| s.to_str())
                .unwrap_or(&exp_lower);
            if base == exp_base {
                // Disambiguate GameCube IPL.bin using region hint in filename if present
                if exp_base == "ipl.bin" {
                    if lower.contains("eur") || lower.contains("pal") {
                        return find_bios_slot("gc", "gc_ipl_eur");
                    } else if lower.contains("jap") || lower.contains("jpn") {
                        return find_bios_slot("gc", "gc_ipl_jap");
                    } else {
                        return find_bios_slot("gc", "gc_ipl_usa");
                    }
                }
                return Some((sys, slot));
            }
        }
    }

    // Heuristics by filename keywords
    if base.contains("prod") && base.ends_with(".keys") {
        return find_bios_slot("switch", "switch_prod_keys");
    }
    if base.contains("title") && base.ends_with(".keys") {
        return find_bios_slot("switch", "switch_title_keys");
    }
    if base.contains("aes_keys") && base.ends_with(".txt") {
        return find_bios_slot("n3ds", "n3ds_aes_keys");
    }
    if base.contains("mcpx") && base.ends_with(".bin") {
        return find_bios_slot("xbox", "xbox_mcpx");
    }
    if (base.contains("complex") || base.contains("xbox")) && base.ends_with(".bin") {
        return find_bios_slot("xbox", "xbox_bios");
    }
    if base.ends_with(".qcow2") && base.contains("xbox") {
        return find_bios_slot("xbox", "xbox_hdd");
    }

    None
}

pub fn identify_bios_file(
    filename: &str,
    path: &Path,
    hashes: &FileHashes,
    target_system: Option<&str>,
    target_slot: Option<&str>,
) -> Option<IdentifiedBios> {
    let lower_name = filename.to_ascii_lowercase();

    // 1. Check exact MD5 match in known database
    let md5_match = lookup_known_md5(&hashes.md5);

    // If targeted to a specific system/slot, use that slot as destination but still verify!
    if let (Some(tsys), Some(tslot)) = (target_system, target_slot) {
        if let Some((sys_def, slot_def)) = find_bios_slot(tsys, tslot) {
            return Some(analyze_for_slot(
                sys_def.system_id,
                slot_def,
                filename,
                path,
                hashes,
                md5_match,
            ));
        }
    }

    // 2. Auto-detect by exact MD5
    if let Some(meta) = md5_match {
        if let Some((_, slot_def)) = find_bios_slot(meta.system_id, meta.slot_id) {
            let mut extra = Some("Hash MD5 officiel vérifié".to_string());
            let mut version = Some(meta.version.to_string());
            let mut region = Some(meta.region.to_string());
            let mut languages = Some(meta.languages.to_string());

            if meta.system_id == "ps2" {
                if let Some(rv) = inspect_ps2_romver_file(path) {
                    version = Some(format!("{} ({})", rv.version, rv.date));
                    region = Some(rv.region);
                    languages = Some(rv.languages);
                    extra = Some(format!("MD5 vérifié • ROMVER {}", rv.raw));
                }
            }

            return Some(IdentifiedBios {
                system_id: meta.system_id.to_string(),
                slot_id: meta.slot_id.to_string(),
                kind: slot_def.kind.to_string(),
                detected_name: meta.name.to_string(),
                detected_version: version,
                detected_region: region,
                detected_languages: languages,
                extra_info: extra,
                verification_status: "verified".to_string(),
            });
        }
    }

    // 3. Dedicated binary/content inspectors for auto-detection

    // 3a. PS2 ROMVER inspector (4 MiB dump)
    if hashes.file_size == 4_194_304 || lower_name.contains("scph") && hashes.file_size >= 4_000_000 {
        if let Some(rv) = inspect_ps2_romver_file(path) {
            return Some(IdentifiedBios {
                system_id: "ps2".to_string(),
                slot_id: rv.slot_id.clone(),
                kind: "bios".to_string(),
                detected_name: format!("PlayStation 2 BIOS ({})", rv.region),
                detected_version: Some(format!("{} ({})", rv.version, rv.date)),
                detected_region: Some(rv.region),
                detected_languages: Some(rv.languages),
                extra_info: Some(format!("ROMVER {}", rv.raw)),
                verification_status: if hashes.file_size == 4_194_304 {
                    "verified".to_string()
                } else {
                    "warning".to_string()
                },
            });
        }
    }

    // 3b. Switch prod.keys / title.keys
    if lower_name.ends_with(".keys") {
        if let Ok(text) = fs::read_to_string(path) {
            if let Some(info) = inspect_switch_keys_text(&text, filename) {
                let slot_id = if info.is_prod_keys {
                    "switch_prod_keys"
                } else {
                    "switch_title_keys"
                };
                return Some(IdentifiedBios {
                    system_id: "switch".to_string(),
                    slot_id: slot_id.to_string(),
                    kind: "keys".to_string(),
                    detected_name: if info.is_prod_keys {
                        "Nintendo Switch prod.keys".to_string()
                    } else {
                        "Nintendo Switch title.keys".to_string()
                    },
                    detected_version: info.hos_generation,
                    detected_region: Some("WORLD".to_string()),
                    detected_languages: Some("MULTI".to_string()),
                    extra_info: Some(info.summary),
                    verification_status: "verified".to_string(),
                });
            }
        }
    }

    // 3c. PS3 / PS Vita .PUP
    if lower_name.ends_with(".pup") {
        if let Some(pup) = inspect_sony_pup_file(path, filename, hashes.file_size) {
            let name = match pup.slot_id.as_str() {
                "ps3_firmware" => "PlayStation 3 Firmware (PS3UPDAT.PUP)",
                "psvita_font" => "PS Vita Font Package (PSP2UPDAT.PUP)",
                _ => "PS Vita Firmware (PSVUPDAT.PUP)",
            };
            return Some(IdentifiedBios {
                system_id: pup.system_id,
                slot_id: pup.slot_id,
                kind: "firmware".to_string(),
                detected_name: name.to_string(),
                detected_version: pup.version_hint,
                detected_region: Some("WORLD".to_string()),
                detected_languages: Some("MULTI".to_string()),
                extra_info: Some(pup.summary),
                verification_status: "verified".to_string(),
            });
        }
    }

    // 3d. ZIP archives: Switch Firmware (.nca) or Neo Geo (neogeo.zip)
    if lower_name.ends_with(".zip") {
        if lower_name == "neogeo.zip" || lower_name.contains("neogeo") {
            if let Some((_, info)) = inspect_neogeo_zip(path) {
                return Some(IdentifiedBios {
                    system_id: "neogeo".to_string(),
                    slot_id: "neogeo_zip".to_string(),
                    kind: "bios".to_string(),
                    detected_name: "SNK Neo Geo BIOS Pack".to_string(),
                    detected_version: None,
                    detected_region: Some("WORLD".to_string()),
                    detected_languages: Some("MULTI".to_string()),
                    extra_info: Some(info),
                    verification_status: "verified".to_string(),
                });
            }
        }
        if let Some(fw) = inspect_switch_firmware_zip(path, filename) {
            return Some(IdentifiedBios {
                system_id: "switch".to_string(),
                slot_id: "switch_firmware".to_string(),
                kind: "firmware".to_string(),
                detected_name: match &fw.detected_version {
                    Some(v) => format!("Nintendo Switch Firmware {}", v),
                    None => "Nintendo Switch Firmware".to_string(),
                },
                detected_version: fw.detected_version,
                detected_region: Some("WORLD".to_string()),
                detected_languages: Some("MULTI".to_string()),
                extra_info: Some(fw.summary),
                verification_status: "verified".to_string(),
            });
        }
    }

    // 3e. 3DS aes_keys.txt
    if lower_name.contains("aes_keys") && lower_name.ends_with(".txt") {
        if let Some((_, info)) = inspect_3ds_aes_keys(path) {
            return Some(IdentifiedBios {
                system_id: "n3ds".to_string(),
                slot_id: "n3ds_aes_keys".to_string(),
                kind: "keys".to_string(),
                detected_name: "Nintendo 3DS AES Keys".to_string(),
                detected_version: None,
                detected_region: Some("WORLD".to_string()),
                detected_languages: Some("MULTI".to_string()),
                extra_info: Some(info),
                verification_status: "verified".to_string(),
            });
        }
    }

    // 4. Fallback: filename match against catalog slots
    if let Some((sys, slot)) = match_slot_by_filename(filename) {
        return Some(analyze_for_slot(
            sys.system_id,
            slot,
            filename,
            path,
            hashes,
            None,
        ));
    }

    None
}

fn analyze_for_slot(
    system_id: &str,
    slot: &BiosSlotDef,
    filename: &str,
    path: &Path,
    hashes: &FileHashes,
    md5_match: Option<&KnownMd5Meta>,
) -> IdentifiedBios {
    // Exact MD5 match for this slot (or same system)
    if let Some(meta) = md5_match {
        let same_slot = meta.slot_id == slot.slot_id
            || slot.known_md5s.iter().any(|m| m.eq_ignore_ascii_case(&hashes.md5));
        let mut extra = if same_slot {
            "Hash MD5 officiel vérifié".to_string()
        } else {
            format!(
                "MD5 reconnu comme {} ({})",
                meta.name, meta.region
            )
        };
        let mut version = Some(meta.version.to_string());
        if system_id == "ps2" {
            if let Some(rv) = inspect_ps2_romver_file(path) {
                version = Some(format!("{} ({})", rv.version, rv.date));
                extra = format!("MD5 vérifié • ROMVER {}", rv.raw);
            }
        }
        return IdentifiedBios {
            system_id: system_id.to_string(),
            slot_id: slot.slot_id.to_string(),
            kind: slot.kind.to_string(),
            detected_name: meta.name.to_string(),
            detected_version: version,
            detected_region: Some(meta.region.to_string()),
            detected_languages: Some(meta.languages.to_string()),
            extra_info: Some(extra),
            verification_status: if same_slot {
                "verified".to_string()
            } else {
                "warning".to_string()
            },
        };
    }

    // Specialized slot inspectors
    match (system_id, slot.slot_id) {
        ("ps2", _) => {
            if let Some(rv) = inspect_ps2_romver_file(path) {
                let status = if hashes.file_size == 4_194_304 {
                    "verified"
                } else {
                    "warning"
                };
                return IdentifiedBios {
                    system_id: "ps2".to_string(),
                    slot_id: slot.slot_id.to_string(),
                    kind: slot.kind.to_string(),
                    detected_name: format!("PlayStation 2 BIOS ({})", rv.region),
                    detected_version: Some(format!("{} ({})", rv.version, rv.date)),
                    detected_region: Some(rv.region),
                    detected_languages: Some(rv.languages),
                    extra_info: Some(format!("ROMVER {}", rv.raw)),
                    verification_status: status.to_string(),
                };
            }
        }
        ("switch", "switch_prod_keys") | ("switch", "switch_title_keys") => {
            if let Ok(text) = fs::read_to_string(path) {
                if let Some(info) = inspect_switch_keys_text(&text, filename) {
                    return IdentifiedBios {
                        system_id: "switch".to_string(),
                        slot_id: slot.slot_id.to_string(),
                        kind: "keys".to_string(),
                        detected_name: slot.label.to_string(),
                        detected_version: info.hos_generation,
                        detected_region: Some("WORLD".to_string()),
                        detected_languages: Some("MULTI".to_string()),
                        extra_info: Some(info.summary),
                        verification_status: "verified".to_string(),
                    };
                }
            }
            return IdentifiedBios {
                system_id: "switch".to_string(),
                slot_id: slot.slot_id.to_string(),
                kind: "keys".to_string(),
                detected_name: slot.label.to_string(),
                detected_version: None,
                detected_region: Some("WORLD".to_string()),
                detected_languages: Some("MULTI".to_string()),
                extra_info: Some("Format de clés non reconnu (attendu : clé = hex)".to_string()),
                verification_status: "warning".to_string(),
            };
        }
        ("switch", "switch_firmware") => {
            if let Some(fw) = inspect_switch_firmware_zip(path, filename) {
                return IdentifiedBios {
                    system_id: "switch".to_string(),
                    slot_id: slot.slot_id.to_string(),
                    kind: "firmware".to_string(),
                    detected_name: match &fw.detected_version {
                        Some(v) => format!("Nintendo Switch Firmware {}", v),
                        None => "Nintendo Switch Firmware".to_string(),
                    },
                    detected_version: fw.detected_version,
                    detected_region: Some("WORLD".to_string()),
                    detected_languages: Some("MULTI".to_string()),
                    extra_info: Some(fw.summary),
                    verification_status: "verified".to_string(),
                };
            }
            return IdentifiedBios {
                system_id: "switch".to_string(),
                slot_id: slot.slot_id.to_string(),
                kind: "firmware".to_string(),
                detected_name: slot.label.to_string(),
                detected_version: None,
                detected_region: Some("WORLD".to_string()),
                detected_languages: Some("MULTI".to_string()),
                extra_info: Some("Archive ZIP sans fichiers .nca détectés".to_string()),
                verification_status: "warning".to_string(),
            };
        }
        ("ps3", _) | ("psvita", _) => {
            if let Some(pup) = inspect_sony_pup_file(path, filename, hashes.file_size) {
                return IdentifiedBios {
                    system_id: system_id.to_string(),
                    slot_id: slot.slot_id.to_string(),
                    kind: "firmware".to_string(),
                    detected_name: slot.label.to_string(),
                    detected_version: pup.version_hint,
                    detected_region: Some("WORLD".to_string()),
                    detected_languages: Some("MULTI".to_string()),
                    extra_info: Some(pup.summary),
                    verification_status: "verified".to_string(),
                };
            }
            return IdentifiedBios {
                system_id: system_id.to_string(),
                slot_id: slot.slot_id.to_string(),
                kind: "firmware".to_string(),
                detected_name: slot.label.to_string(),
                detected_version: None,
                detected_region: Some("WORLD".to_string()),
                detected_languages: Some("MULTI".to_string()),
                extra_info: Some("Signature binaire SCEUF absente".to_string()),
                verification_status: "warning".to_string(),
            };
        }
        ("n3ds", "n3ds_aes_keys") => {
            if let Some((_, info)) = inspect_3ds_aes_keys(path) {
                return IdentifiedBios {
                    system_id: "n3ds".to_string(),
                    slot_id: slot.slot_id.to_string(),
                    kind: "keys".to_string(),
                    detected_name: slot.label.to_string(),
                    detected_version: None,
                    detected_region: Some("WORLD".to_string()),
                    detected_languages: Some("MULTI".to_string()),
                    extra_info: Some(info),
                    verification_status: "verified".to_string(),
                };
            }
        }
        ("amiga", _) => {
            if let Some((ver, info)) = inspect_amiga_kickstart(path) {
                let status = match slot.expected_size {
                    Some(exp) if exp != hashes.file_size => "warning",
                    _ => "unverified",
                };
                return IdentifiedBios {
                    system_id: "amiga".to_string(),
                    slot_id: slot.slot_id.to_string(),
                    kind: "bios".to_string(),
                    detected_name: slot.label.to_string(),
                    detected_version: Some(ver),
                    detected_region: Some(slot.region.to_string()),
                    detected_languages: Some(slot.languages.to_string()),
                    extra_info: Some(info),
                    verification_status: status.to_string(),
                };
            }
        }
        ("neogeo", _) => {
            if let Some((_, info)) = inspect_neogeo_zip(path) {
                return IdentifiedBios {
                    system_id: "neogeo".to_string(),
                    slot_id: slot.slot_id.to_string(),
                    kind: "bios".to_string(),
                    detected_name: slot.label.to_string(),
                    detected_version: None,
                    detected_region: Some("WORLD".to_string()),
                    detected_languages: Some("MULTI".to_string()),
                    extra_info: Some(info),
                    verification_status: "verified".to_string(),
                };
            }
        }
        _ => {}
    }

    // Generic size check fallback
    let (status, extra) = match slot.expected_size {
        Some(exp) if exp != hashes.file_size => {
            // Allow 1 MiB Xbox Flash BIOS as valid alternative to 256 KiB
            if system_id == "xbox" && slot.slot_id == "xbox_bios" && hashes.file_size == 1_048_576 {
                ("unverified", Some("BIOS Xbox 1 Mo (MD5 non répertorié)".to_string()))
            } else {
                (
                    "warning",
                    Some(format!(
                        "Taille inattendue : {} o (attendu : {} o)",
                        hashes.file_size, exp
                    )),
                )
            }
        }
        Some(_) => (
            "unverified",
            Some("Taille conforme, MD5 non répertorié dans la base officielle".to_string()),
        ),
        None => ("unverified", None),
    };

    IdentifiedBios {
        system_id: system_id.to_string(),
        slot_id: slot.slot_id.to_string(),
        kind: slot.kind.to_string(),
        detected_name: slot.label.to_string(),
        detected_version: None,
        detected_region: Some(slot.region.to_string()),
        detected_languages: Some(slot.languages.to_string()),
        extra_info: extra,
        verification_status: status.to_string(),
    }
}

// ============================================================================
// 4. API DTOs
// ============================================================================

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct BiosFileInfo {
    pub id: i64,
    pub system_id: String,
    pub slot_id: String,
    pub kind: String,
    pub filename: String,
    pub file_size: i64,
    pub md5: Option<String>,
    pub sha1: Option<String>,
    pub crc32: Option<String>,
    pub detected_name: Option<String>,
    pub detected_version: Option<String>,
    pub detected_region: Option<String>,
    pub detected_languages: Option<String>,
    pub extra_info: Option<String>,
    pub verification_status: String,
    pub uploaded_by: Option<String>,
    pub created_at: String,
    pub updated_at: String,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct BiosSlotSummary {
    pub slot_id: String,
    pub label: String,
    pub expected_filename: String,
    pub kind: String,
    pub region: String,
    pub languages: String,
    pub required: bool,
    pub expected_size: Option<u64>,
    pub file: Option<BiosFileInfo>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct BiosConsoleSummary {
    pub system_id: String,
    pub name: String,
    pub short_name: String,
    pub manufacturer: String,
    pub category: String,
    pub accent_color: String,
    pub deployment_path: String,
    pub emulator_notes: String,
    pub status: String, // "complete" | "partial" | "missing"
    pub required_total: usize,
    pub required_present: usize,
    pub present_count: usize,
    pub total_slots: usize,
    pub total_size_bytes: i64,
    pub slots: Vec<BiosSlotSummary>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct BiosOverviewResponse {
    pub bios_dir: String,
    pub total_consoles: usize,
    pub ready_consoles: usize,
    pub partial_consoles: usize,
    pub missing_consoles: usize,
    pub total_files: usize,
    pub verified_files: usize,
    pub missing_required_slots: usize,
    pub total_size_bytes: i64,
    pub switch_prod_keys_synced: bool,
    pub consoles: Vec<BiosConsoleSummary>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct BiosUploadItemResult {
    pub original_filename: String,
    pub ok: bool,
    pub error: Option<String>,
    pub system_id: Option<String>,
    pub system_name: Option<String>,
    pub slot_id: Option<String>,
    pub slot_label: Option<String>,
    pub file: Option<BiosFileInfo>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct BiosUploadResponse {
    pub results: Vec<BiosUploadItemResult>,
    pub uploaded_count: usize,
    pub failed_count: usize,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct BiosScanResult {
    pub scanned_files: usize,
    pub indexed_files: usize,
    pub removed_missing: usize,
    pub unmatched_files: Vec<String>,
}

// ============================================================================
// 5. DB & Filesystem Helpers
// ============================================================================

fn sanitize_filename(name: &str) -> String {
    let base = Path::new(name)
        .file_name()
        .and_then(|s| s.to_str())
        .unwrap_or("bios.bin");
    let cleaned: String = base
        .chars()
        .map(|c| {
            if c.is_ascii_alphanumeric() || matches!(c, '.' | '-' | '_' | ' ' | '(' | ')') {
                c
            } else {
                '_'
            }
        })
        .collect();
    let trimmed = cleaned.trim().trim_start_matches('.');
    if trimmed.is_empty() {
        "bios.bin".to_string()
    } else {
        trimmed.to_string()
    }
}

fn row_to_bios_file(r: &rusqlite::Row) -> rusqlite::Result<BiosFileInfo> {
    Ok(BiosFileInfo {
        id: r.get(0)?,
        system_id: r.get(1)?,
        slot_id: r.get(2)?,
        kind: r.get(3)?,
        filename: r.get(4)?,
        file_size: r.get(5)?,
        md5: r.get(6)?,
        sha1: r.get(7)?,
        crc32: r.get(8)?,
        detected_name: r.get(9)?,
        detected_version: r.get(10)?,
        detected_region: r.get(11)?,
        detected_languages: r.get(12)?,
        extra_info: r.get(13)?,
        verification_status: r.get(14)?,
        uploaded_by: r.get(15)?,
        created_at: r.get(16)?,
        updated_at: r.get(17)?,
    })
}

fn load_all_bios_files(conn: &Connection) -> Vec<BiosFileInfo> {
    let Ok(mut stmt) = conn.prepare(
        "SELECT id, system_id, slot_id, kind, filename, file_size, md5, sha1, crc32,
                detected_name, detected_version, detected_region, detected_languages,
                extra_info, verification_status, uploaded_by, created_at, updated_at
         FROM bios_files
         ORDER BY updated_at DESC",
    ) else {
        return Vec::new();
    };
    stmt.query_map([], row_to_bios_file)
        .ok()
        .map(|rows| rows.filter_map(|r| r.ok()).collect())
        .unwrap_or_default()
}

fn sync_switch_prod_keys(data_dir: &Path, src_path: &Path) {
    let keys_dir = data_dir.join("keys");
    let _ = fs::create_dir_all(&keys_dir);
    let dest = keys_dir.join("prod.keys");
    let _ = fs::copy(src_path, &dest);
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        let _ = fs::set_permissions(&dest, fs::Permissions::from_mode(0o600));
    }
}

fn remove_synced_switch_prod_keys(data_dir: &Path) {
    let dest = data_dir.join("keys").join("prod.keys");
    if dest.exists() {
        let _ = fs::remove_file(dest);
    }
}

fn upsert_bios_record(
    conn: &Connection,
    ident: &IdentifiedBios,
    filename: &str,
    stored_path: &Path,
    hashes: &FileHashes,
    uploaded_by: Option<&str>,
    remove_replaced_file: bool,
) -> rusqlite::Result<BiosFileInfo> {
    let stored_str = stored_path.to_string_lossy().to_string();
    let now = Utc::now().to_rfc3339();

    // Remove any previous DB row (and stale file if path differs and explicitly requested) for the same (system_id, slot_id)
    let existing: Vec<(i64, String)> = conn
        .prepare("SELECT id, stored_path FROM bios_files WHERE system_id = ?1 AND slot_id = ?2")?
        .query_map(params![ident.system_id, ident.slot_id], |r| {
            Ok((r.get(0)?, r.get(1)?))
        })?
        .filter_map(|r| r.ok())
        .collect();

    for (old_id, old_path) in existing {
        if remove_replaced_file && old_path != stored_str {
            let _ = fs::remove_file(&old_path);
        }
        let _ = conn.execute("DELETE FROM bios_files WHERE id = ?1", params![old_id]);
    }

    conn.execute(
        "INSERT INTO bios_files (
            system_id, slot_id, kind, filename, stored_path, file_size,
            md5, sha1, crc32, detected_name, detected_version, detected_region,
            detected_languages, extra_info, verification_status, uploaded_by,
            created_at, updated_at
        ) VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8, ?9, ?10, ?11, ?12, ?13, ?14, ?15, ?16, ?17, ?18)
        ON CONFLICT(stored_path) DO UPDATE SET
            system_id = excluded.system_id,
            slot_id = excluded.slot_id,
            kind = excluded.kind,
            filename = excluded.filename,
            file_size = excluded.file_size,
            md5 = excluded.md5,
            sha1 = excluded.sha1,
            crc32 = excluded.crc32,
            detected_name = excluded.detected_name,
            detected_version = excluded.detected_version,
            detected_region = excluded.detected_region,
            detected_languages = excluded.detected_languages,
            extra_info = excluded.extra_info,
            verification_status = excluded.verification_status,
            uploaded_by = COALESCE(excluded.uploaded_by, bios_files.uploaded_by),
            updated_at = excluded.updated_at",
        params![
            ident.system_id,
            ident.slot_id,
            ident.kind,
            filename,
            stored_str,
            hashes.file_size as i64,
            hashes.md5,
            hashes.sha1,
            hashes.crc32,
            ident.detected_name,
            ident.detected_version,
            ident.detected_region,
            ident.detected_languages,
            ident.extra_info,
            ident.verification_status,
            uploaded_by,
            now,
            now
        ],
    )?;

    conn.query_row(
        "SELECT id, system_id, slot_id, kind, filename, file_size, md5, sha1, crc32,
                detected_name, detected_version, detected_region, detected_languages,
                extra_info, verification_status, uploaded_by, created_at, updated_at
         FROM bios_files WHERE stored_path = ?1",
        params![stored_str],
        row_to_bios_file,
    )
}

// ============================================================================
// 6. Axum Route Handlers
// ============================================================================

pub async fn get_bios_overview(
    _auth: AuthUser,
    State(state): State<Arc<AppState>>,
) -> impl IntoResponse {
    let conn = match state.db.get() {
        Ok(c) => c,
        Err(e) => {
            return (
                StatusCode::INTERNAL_SERVER_ERROR,
                Json(serde_json::json!({ "error": e.to_string() })),
            )
                .into_response()
        }
    };

    let all_files = load_all_bios_files(&conn);
    let mut by_key: HashMap<(String, String), BiosFileInfo> = HashMap::new();
    for f in &all_files {
        by_key
            .entry((f.system_id.clone(), f.slot_id.clone()))
            .or_insert_with(|| f.clone());
    }

    let mut consoles = Vec::with_capacity(BIOS_CATALOG.len());
    let mut ready_consoles = 0usize;
    let mut partial_consoles = 0usize;
    let mut missing_consoles = 0usize;
    let mut missing_required_slots = 0usize;

    for def in BIOS_CATALOG {
        let Some(sys) = find_system(def.system_id) else {
            continue;
        };

        let mut slots = Vec::with_capacity(def.slots.len());
        let mut required_total = 0usize;
        let mut required_present = 0usize;
        let mut present_count = 0usize;
        let mut console_size = 0i64;

        for sl in def.slots {
            if sl.required {
                required_total += 1;
            }
            let file = by_key.get(&(def.system_id.to_string(), sl.slot_id.to_string())).cloned();
            if let Some(ref f) = file {
                present_count += 1;
                console_size += f.file_size;
                if sl.required {
                    required_present += 1;
                }
            } else if sl.required {
                missing_required_slots += 1;
            }

            slots.push(BiosSlotSummary {
                slot_id: sl.slot_id.to_string(),
                label: sl.label.to_string(),
                expected_filename: sl.expected_filename.to_string(),
                kind: sl.kind.to_string(),
                region: sl.region.to_string(),
                languages: sl.languages.to_string(),
                required: sl.required,
                expected_size: sl.expected_size,
                file,
            });
        }

        let status = if required_total == 0 {
            if present_count > 0 {
                "complete"
            } else {
                "missing"
            }
        } else if required_present == required_total {
            "complete"
        } else if present_count > 0 {
            "partial"
        } else {
            "missing"
        };

        match status {
            "complete" => ready_consoles += 1,
            "partial" => partial_consoles += 1,
            _ => missing_consoles += 1,
        }

        consoles.push(BiosConsoleSummary {
            system_id: sys.id.to_string(),
            name: sys.name.to_string(),
            short_name: sys.short_name.to_string(),
            manufacturer: sys.manufacturer.to_string(),
            category: sys.category.to_string(),
            accent_color: sys.accent_color.to_string(),
            deployment_path: def.deployment_path.to_string(),
            emulator_notes: def.emulator_notes.to_string(),
            status: status.to_string(),
            required_total,
            required_present,
            present_count,
            total_slots: def.slots.len(),
            total_size_bytes: console_size,
            slots,
        });
    }

    let total_files = all_files.len();
    let verified_files = all_files
        .iter()
        .filter(|f| f.verification_status == "verified")
        .count();
    let total_size_bytes: i64 = all_files.iter().map(|f| f.file_size).sum();
    let switch_prod_keys_synced = state
        .config
        .data_dir
        .join("keys")
        .join("prod.keys")
        .is_file();

    Json(BiosOverviewResponse {
        bios_dir: state.config.bios_dir().to_string_lossy().to_string(),
        total_consoles: consoles.len(),
        ready_consoles,
        partial_consoles,
        missing_consoles,
        total_files,
        verified_files,
        missing_required_slots,
        total_size_bytes,
        switch_prod_keys_synced,
        consoles,
    })
    .into_response()
}

pub async fn upload_bios(
    auth: AuthUser,
    State(state): State<Arc<AppState>>,
    mut multipart: Multipart,
) -> impl IntoResponse {
    if !auth.can_import && !auth.is_admin() {
        return (
            StatusCode::FORBIDDEN,
            Json(serde_json::json!({ "error": "Permission d'import requise" })),
        )
            .into_response();
    }

    let mut target_system: Option<String> = None;
    let mut target_slot: Option<String> = None;
    let mut staged_uploads: Vec<(String, PathBuf)> = Vec::new();

    let tmp_dir = state
        .config
        .staging_dir()
        .join(format!("bios_upload_{}", uuid::Uuid::new_v4()));
    let _ = fs::create_dir_all(&tmp_dir);

    loop {
        let mut field = match multipart.next_field().await {
            Ok(Some(f)) => f,
            Ok(None) => break,
            Err(e) => {
                let _ = fs::remove_dir_all(&tmp_dir);
                let status = e.status();
                return (
                    status,
                    Json(serde_json::json!({
                        "error": format!("Erreur lors de la réception du formulaire multipart : {}", e)
                    })),
                )
                    .into_response();
            }
        };
        let name = field.name().unwrap_or("").to_string();
        if name == "system_id" {
            match field.text().await {
                Ok(val) => {
                    let trimmed = val.trim().to_string();
                    if !trimmed.is_empty() {
                        target_system = Some(trimmed);
                    }
                }
                Err(e) => {
                    let _ = fs::remove_dir_all(&tmp_dir);
                    let status = e.status();
                    return (
                        status,
                        Json(serde_json::json!({ "error": format!("Champ system_id invalide : {}", e) })),
                    )
                        .into_response();
                }
            }
            continue;
        }
        if name == "slot_id" {
            match field.text().await {
                Ok(val) => {
                    let trimmed = val.trim().to_string();
                    if !trimmed.is_empty() {
                        target_slot = Some(trimmed);
                    }
                }
                Err(e) => {
                    let _ = fs::remove_dir_all(&tmp_dir);
                    let status = e.status();
                    return (
                        status,
                        Json(serde_json::json!({ "error": format!("Champ slot_id invalide : {}", e) })),
                    )
                        .into_response();
                }
            }
            continue;
        }

        let orig_name = field
            .file_name()
            .map(|s| s.to_string())
            .unwrap_or_else(|| "bios.bin".to_string());
        let safe_name = sanitize_filename(&orig_name);
        let tmp_path = tmp_dir.join(format!("{}_{}", staged_uploads.len(), safe_name));

        let mut out = match File::create(&tmp_path) {
            Ok(f) => f,
            Err(e) => {
                let _ = fs::remove_dir_all(&tmp_dir);
                return (
                    StatusCode::INTERNAL_SERVER_ERROR,
                    Json(serde_json::json!({ "error": format!("Impossible d'écrire le fichier temporaire : {}", e) })),
                )
                    .into_response();
            }
        };

        let mut written = 0u64;
        loop {
            match field.chunk().await {
                Ok(Some(chunk)) => {
                    if let Err(e) = out.write_all(&chunk) {
                        let _ = fs::remove_dir_all(&tmp_dir);
                        return (
                            StatusCode::INTERNAL_SERVER_ERROR,
                            Json(serde_json::json!({ "error": format!("Erreur d'écriture : {}", e) })),
                        )
                            .into_response();
                    }
                    written += chunk.len() as u64;
                }
                Ok(None) => break,
                Err(e) => {
                    let _ = fs::remove_dir_all(&tmp_dir);
                    let status = e.status();
                    return (
                        status,
                        Json(serde_json::json!({
                            "error": format!("Upload interrompu ou trop volumineux : {}", e)
                        })),
                    )
                        .into_response();
                }
            }
        }
        let _ = out.flush();

        if written > 0 {
            staged_uploads.push((orig_name, tmp_path));
        } else {
            let _ = fs::remove_file(&tmp_path);
        }
    }

    if staged_uploads.is_empty() {
        let _ = fs::remove_dir_all(&tmp_dir);
        return (
            StatusCode::BAD_REQUEST,
            Json(serde_json::json!({ "error": "Aucun fichier valide reçu" })),
        )
            .into_response();
    }

    let bios_dir = state.config.bios_dir();
    let data_dir = state.config.data_dir.clone();
    let db = state.db.clone();
    let username = auth.username.clone();
    let user_id = auth.id;

    let res = tokio::task::spawn_blocking(move || {
        let mut results = Vec::with_capacity(staged_uploads.len());
        let mut uploaded_count = 0usize;
        let mut failed_count = 0usize;

        for (orig_name, tmp_path) in staged_uploads {
            let hashes = match compute_hashes_streaming(&tmp_path) {
                Ok(h) => h,
                Err(e) => {
                    failed_count += 1;
                    results.push(BiosUploadItemResult {
                        original_filename: orig_name,
                        ok: false,
                        error: Some(format!("Erreur de lecture/hash : {}", e)),
                        system_id: None,
                        system_name: None,
                        slot_id: None,
                        slot_label: None,
                        file: None,
                    });
                    continue;
                }
            };

            let Some(ident) = identify_bios_file(
                &orig_name,
                &tmp_path,
                &hashes,
                target_system.as_deref(),
                target_slot.as_deref(),
            ) else {
                failed_count += 1;
                results.push(BiosUploadItemResult {
                    original_filename: orig_name,
                    ok: false,
                    error: Some(
                        "Impossible d'identifier automatiquement ce BIOS/Firmware. Utilisez l'import ciblé sur l'emplacement souhaité.".to_string(),
                    ),
                    system_id: None,
                    system_name: None,
                    slot_id: None,
                    slot_label: None,
                    file: None,
                });
                continue;
            };

            let dest_dir = bios_dir.join(&ident.system_id).join(&ident.slot_id);
            if let Err(e) = fs::create_dir_all(&dest_dir) {
                failed_count += 1;
                results.push(BiosUploadItemResult {
                    original_filename: orig_name,
                    ok: false,
                    error: Some(format!("Impossible de créer le dossier BIOS : {}", e)),
                    system_id: Some(ident.system_id),
                    system_name: None,
                    slot_id: Some(ident.slot_id),
                    slot_label: None,
                    file: None,
                });
                continue;
            }

            let safe_name = sanitize_filename(&orig_name);
            let dest_path = dest_dir.join(&safe_name);
            if fs::rename(&tmp_path, &dest_path).is_err() {
                if let Err(e) = fs::copy(&tmp_path, &dest_path) {
                    failed_count += 1;
                    results.push(BiosUploadItemResult {
                        original_filename: orig_name,
                        ok: false,
                        error: Some(format!("Impossible d'enregistrer le fichier : {}", e)),
                        system_id: Some(ident.system_id),
                        system_name: None,
                        slot_id: Some(ident.slot_id),
                        slot_label: None,
                        file: None,
                    });
                    continue;
                }
                let _ = fs::remove_file(&tmp_path);
            }

            if ident.system_id == "switch" && ident.slot_id == "switch_prod_keys" {
                sync_switch_prod_keys(&data_dir, &dest_path);
            }

            let saved = match db.get() {
                Ok(conn) => upsert_bios_record(
                    &conn,
                    &ident,
                    &safe_name,
                    &dest_path,
                    &hashes,
                    Some(&username),
                    true,
                ),
                Err(e) => Err(rusqlite::Error::InvalidParameterName(e.to_string())),
            };

            let sys_name = find_system(&ident.system_id).map(|s| s.name.to_string());
            let slot_label = find_bios_slot(&ident.system_id, &ident.slot_id)
                .map(|(_, sl)| sl.label.to_string());

            match saved {
                Ok(file_info) => {
                    uploaded_count += 1;
                    log_event(
                        &db,
                        Some(user_id),
                        &username,
                        "upload_bios",
                        "bios",
                        Some("bios"),
                        Some(&file_info.id.to_string()),
                        Some(&safe_name),
                        Some(&format!(
                            "{} / {} ({})",
                            ident.system_id, ident.slot_id, ident.verification_status
                        )),
                    );
                    results.push(BiosUploadItemResult {
                        original_filename: orig_name,
                        ok: true,
                        error: None,
                        system_id: Some(ident.system_id),
                        system_name: sys_name,
                        slot_id: Some(ident.slot_id),
                        slot_label,
                        file: Some(file_info),
                    });
                }
                Err(e) => {
                    failed_count += 1;
                    results.push(BiosUploadItemResult {
                        original_filename: orig_name,
                        ok: false,
                        error: Some(format!("Erreur base de données : {}", e)),
                        system_id: Some(ident.system_id),
                        system_name: sys_name,
                        slot_id: Some(ident.slot_id),
                        slot_label,
                        file: None,
                    });
                }
            }
        }

        let _ = fs::remove_dir_all(&tmp_dir);

        BiosUploadResponse {
            results,
            uploaded_count,
            failed_count,
        }
    })
    .await;

    match res {
        Ok(resp) => Json(resp).into_response(),
        Err(e) => (
            StatusCode::INTERNAL_SERVER_ERROR,
            Json(serde_json::json!({ "error": format!("Erreur interne : {}", e) })),
        )
            .into_response(),
    }
}

pub async fn download_bios_file(
    auth: AuthUser,
    State(state): State<Arc<AppState>>,
    AxumPath(bios_id): AxumPath<i64>,
) -> impl IntoResponse {
    if !auth.can_download && !auth.is_admin() {
        return (
            StatusCode::FORBIDDEN,
            Json(serde_json::json!({ "error": "Permission de téléchargement requise" })),
        )
            .into_response();
    }

    let row: Option<(String, String, String)> = {
        let conn = match state.db.get() {
            Ok(c) => c,
            Err(_) => return StatusCode::INTERNAL_SERVER_ERROR.into_response(),
        };
        conn.query_row(
            "SELECT filename, stored_path, system_id FROM bios_files WHERE id = ?1",
            params![bios_id],
            |r| Ok((r.get(0)?, r.get(1)?, r.get(2)?)),
        )
        .ok()
    };

    let Some((filename, stored_path, system_id)) = row else {
        return (
            StatusCode::NOT_FOUND,
            Json(serde_json::json!({ "error": "Fichier BIOS introuvable" })),
        )
            .into_response();
    };

    let file = match tokio::fs::File::open(&stored_path).await {
        Ok(f) => f,
        Err(_) => {
            return (
                StatusCode::NOT_FOUND,
                Json(serde_json::json!({ "error": "Fichier BIOS introuvable sur le disque" })),
            )
                .into_response()
        }
    };

    log_event(
        &state.db,
        Some(auth.id),
        &auth.username,
        "download_bios",
        "bios",
        Some("bios"),
        Some(&bios_id.to_string()),
        Some(&filename),
        Some(&format!("Téléchargement BIOS ({})", system_id)),
    );

    let size = file.metadata().await.map(|m| m.len()).unwrap_or(0);
    let stream = ReaderStream::new(file);
    let body = Body::from_stream(stream);

    let safe_name = filename.replace('"', "_");
    let mut headers = HeaderMap::new();
    headers.insert(
        header::CONTENT_TYPE,
        HeaderValue::from_static("application/octet-stream"),
    );
    if let Ok(cd) = HeaderValue::from_str(&format!("attachment; filename=\"{}\"", safe_name)) {
        headers.insert(header::CONTENT_DISPOSITION, cd);
    }
    if size > 0 {
        if let Ok(cl) = HeaderValue::from_str(&size.to_string()) {
            headers.insert(header::CONTENT_LENGTH, cl);
        }
    }

    (StatusCode::OK, headers, body).into_response()
}

pub async fn delete_bios_file(
    admin: AdminUser,
    State(state): State<Arc<AppState>>,
    AxumPath(bios_id): AxumPath<i64>,
) -> impl IntoResponse {
    let conn = match state.db.get() {
        Ok(c) => c,
        Err(e) => {
            return (
                StatusCode::INTERNAL_SERVER_ERROR,
                Json(serde_json::json!({ "error": e.to_string() })),
            )
                .into_response()
        }
    };

    let row: Option<(String, String, String, String)> = conn
        .query_row(
            "SELECT system_id, slot_id, filename, stored_path FROM bios_files WHERE id = ?1",
            params![bios_id],
            |r| Ok((r.get(0)?, r.get(1)?, r.get(2)?, r.get(3)?)),
        )
        .ok();

    let Some((system_id, slot_id, filename, stored_path)) = row else {
        return (
            StatusCode::NOT_FOUND,
            Json(serde_json::json!({ "error": "Fichier BIOS introuvable" })),
        )
            .into_response();
    };

    let p = Path::new(&stored_path);
    if p.exists() {
        let _ = fs::remove_file(p);
    }
    let _ = conn.execute("DELETE FROM bios_files WHERE id = ?1", params![bios_id]);

    if system_id == "switch" && slot_id == "switch_prod_keys" {
        remove_synced_switch_prod_keys(&state.config.data_dir);
    }

    log_event(
        &state.db,
        Some(admin.0.id),
        &admin.0.username,
        "delete_bios",
        "bios",
        Some("bios"),
        Some(&bios_id.to_string()),
        Some(&filename),
        Some(&format!("Suppression BIOS ({}/{})", system_id, slot_id)),
    );

    Json(serde_json::json!({ "ok": true })).into_response()
}

pub async fn scan_bios_dir(
    admin: AdminUser,
    State(state): State<Arc<AppState>>,
) -> impl IntoResponse {
    let bios_dir = state.config.bios_dir();
    let data_dir = state.config.data_dir.clone();
    let db = state.db.clone();
    let user_id = admin.0.id;
    let username = admin.0.username.clone();

    let res = tokio::task::spawn_blocking(move || {
        let mut scanned_files = 0usize;
        let mut indexed_files = 0usize;
        let mut removed_missing = 0usize;
        let mut unmatched_files = Vec::new();

        let _ = fs::create_dir_all(&bios_dir);

        if let Ok(conn) = db.get() {
            // 1. Prune DB records whose files no longer exist on disk
            let existing: Vec<(i64, String, String, String)> = conn
                .prepare("SELECT id, stored_path, system_id, slot_id FROM bios_files")
                .ok()
                .and_then(|mut s| {
                    s.query_map([], |r| Ok((r.get(0)?, r.get(1)?, r.get(2)?, r.get(3)?)))
                        .ok()
                        .map(|rows| rows.filter_map(|r| r.ok()).collect())
                })
                .unwrap_or_default();

            for (id, stored_path, sys_id, sl_id) in existing {
                if !Path::new(&stored_path).is_file() {
                    let _ = conn.execute("DELETE FROM bios_files WHERE id = ?1", params![id]);
                    removed_missing += 1;
                    if sys_id == "switch" && sl_id == "switch_prod_keys" {
                        remove_synced_switch_prod_keys(&data_dir);
                    }
                }
            }

            // 2. Walk bios_dir and re-identify / re-verify all files
            for entry in WalkDir::new(&bios_dir).into_iter().filter_map(|e| e.ok()) {
                if !entry.file_type().is_file() {
                    continue;
                }
                let path = entry.path();
                let filename = match path.file_name().and_then(|s| s.to_str()) {
                    Some(n) if !n.starts_with('.') => n.to_string(),
                    _ => continue,
                };
                scanned_files += 1;

                // Infer optional target system/slot if stored under <bios_dir>/<system_id>/<slot_id>/<file>
                let rel = path.strip_prefix(&bios_dir).ok();
                let (hint_sys, hint_slot) = if let Some(r) = rel {
                    let comps: Vec<String> = r
                        .components()
                        .filter_map(|c| c.as_os_str().to_str().map(|s| s.to_string()))
                        .collect();
                    if comps.len() >= 3 && find_bios_slot(&comps[0], &comps[1]).is_some() {
                        (Some(comps[0].clone()), Some(comps[1].clone()))
                    } else {
                        (None, None)
                    }
                } else {
                    (None, None)
                };

                let Ok(hashes) = compute_hashes_streaming(path) else {
                    continue;
                };

                if let Some(ident) = identify_bios_file(
                    &filename,
                    path,
                    &hashes,
                    hint_sys.as_deref(),
                    hint_slot.as_deref(),
                ) {
                    if upsert_bios_record(&conn, &ident, &filename, path, &hashes, None, false)
                        .is_ok()
                    {
                        indexed_files += 1;
                        if ident.system_id == "switch" && ident.slot_id == "switch_prod_keys" {
                            sync_switch_prod_keys(&data_dir, path);
                        }
                    }
                } else {
                    unmatched_files.push(
                        rel.map(|r| r.to_string_lossy().to_string())
                            .unwrap_or(filename),
                    );
                }
            }
        }

        log_event(
            &db,
            Some(user_id),
            &username,
            "scan_bios",
            "bios",
            Some("bios"),
            None,
            None,
            Some(&format!(
                "{} scanné(s), {} indexé(s), {} supprimé(s)",
                scanned_files, indexed_files, removed_missing
            )),
        );

        BiosScanResult {
            scanned_files,
            indexed_files,
            removed_missing,
            unmatched_files,
        }
    })
    .await;

    match res {
        Ok(report) => Json(report).into_response(),
        Err(e) => (
            StatusCode::INTERNAL_SERVER_ERROR,
            Json(serde_json::json!({ "error": e.to_string() })),
        )
            .into_response(),
    }
}

// ============================================================================
// 7. Unit Tests
// ============================================================================

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn test_catalog_filtering_excludes_biosless_consoles_and_includes_required_ones() {
        let excluded = [
            "nes",
            "snes",
            "n64",
            "gb",
            "gbc",
            "megadrive",
            "mastersystem",
            "gamegear",
            "sega32x",
            "virtualboy",
            "atari2600",
            "atari7800",
            "atarijaguar",
            "wonderswan",
            "wonderswancolor",
            "ngp",
            "ngpc",
            "c64",
            "psp",
            "wii",
            "wiiu",
            "xbox360",
            "pico8",
            "arcade",
            "mame",
            "fbneo",
            "pcengine",
        ];
        for id in excluded {
            assert!(
                find_bios_system(id).is_none(),
                "System '{}' should NOT be in BIOS_CATALOG",
                id
            );
        }

        let included = [
            "psx",
            "ps2",
            "ps3",
            "psvita",
            "switch",
            "gba",
            "nds",
            "n3ds",
            "gc",
            "fds",
            "segacd",
            "saturn",
            "dreamcast",
            "pcenginecd",
            "neogeo",
            "atarilynx",
            "amiga",
            "msx",
            "xbox",
        ];
        for id in included {
            assert!(
                find_bios_system(id).is_some(),
                "System '{}' MUST be in BIOS_CATALOG",
                id
            );
            assert!(
                find_system(id).is_some(),
                "BIOS system '{}' must exist in ESDE_SYSTEMS",
                id
            );
        }
    }

    #[test]
    fn test_exact_md5_lookup() {
        let gba = lookup_known_md5("a860e8c0b6d573d191e4ec7db1b1e4f6")
            .expect("GBA BIOS MD5 should match");
        assert_eq!(gba.system_id, "gba");
        assert_eq!(gba.slot_id, "gba_bios");

        let psx_eu = lookup_known_md5("32736F17079D0B2B7024407C39BD3050")
            .expect("PS1 SCPH-5502 EU MD5 should match case-insensitively");
        assert_eq!(psx_eu.system_id, "psx");
        assert_eq!(psx_eu.slot_id, "psx_scph5502");
        assert_eq!(psx_eu.region, "EU");

        assert!(lookup_known_md5("00000000000000000000000000000000").is_none());
    }

    #[test]
    fn test_ps2_romver_inspector_extracts_version_region_and_date() {
        // Europe v2.00 (2004-06-14)
        let mut eu_blob = vec![0u8; 256];
        eu_blob[32..38].copy_from_slice(b"ROMVER");
        eu_blob[48..62].copy_from_slice(b"0200EC20040614");
        let eu = inspect_ps2_romver_bytes(&eu_blob).expect("EU ROMVER should be detected");
        assert_eq!(eu.version, "v2.00");
        assert_eq!(eu.region, "EU");
        assert_eq!(eu.slot_id, "ps2_eu");
        assert_eq!(eu.date, "2004-06-14");
        assert!(eu.languages.contains("FR"));

        // USA v1.60 (2002-02-07)
        let us_blob = b"xxxx0160AC20020207yyyy";
        let us = inspect_ps2_romver_bytes(us_blob).expect("US ROMVER should be detected");
        assert_eq!(us.version, "v1.60");
        assert_eq!(us.region, "US");
        assert_eq!(us.slot_id, "ps2_us");
        assert_eq!(us.date, "2002-02-07");

        // Japan v1.00 (2000-01-17)
        let jp_blob = b"ROMVER\0\00100JC20000117";
        let jp = inspect_ps2_romver_bytes(jp_blob).expect("JP ROMVER should be detected");
        assert_eq!(jp.version, "v1.00");
        assert_eq!(jp.region, "JP");
        assert_eq!(jp.slot_id, "ps2_jp");
        assert_eq!(jp.date, "2000-01-17");
    }

    #[test]
    fn test_switch_prod_keys_inspector_and_no_secret_leak() {
        let secret_hex = "deadbeefcafebabe0123456789abcdef";
        let content = format!(
            "# Switch keys\n\
             header_key = {s}{s}\n\
             master_key_00 = {s}\n\
             master_key_0f = {s}\n\
             master_key_11 = {s}\n",
            s = secret_hex
        );
        let info = inspect_switch_keys_text(&content, "prod.keys")
            .expect("prod.keys should be inspected");
        assert!(info.is_prod_keys);
        assert_eq!(info.key_count, 4);
        assert_eq!(info.highest_master_key, Some(0x11));
        assert_eq!(info.hos_generation.as_deref(), Some("HOS 18.x+"));
        assert!(info.summary.contains("master_key_11"));
        assert!(
            !info.summary.contains(secret_hex),
            "Key values must NEVER leak into summary"
        );
    }

    #[test]
    fn test_switch_firmware_zip_inspector() {
        let tmp = std::env::temp_dir().join(format!(
            "romvault_test_fw_{}.zip",
            uuid::Uuid::new_v4()
        ));
        {
            let f = File::create(&tmp).unwrap();
            let mut zw = zip::ZipWriter::new(f);
            let opts = zip::write::SimpleFileOptions::default();
            for i in 0..5 {
                zw.start_file(format!("010000000000000{}.nca", i), opts)
                    .unwrap();
                zw.write_all(b"NCA3").unwrap();
            }
            zw.finish().unwrap();
        }

        let fw = inspect_switch_firmware_zip(&tmp, "Firmware 19.0.1.zip")
            .expect("Switch firmware zip should be detected");
        let _ = fs::remove_file(&tmp);

        assert_eq!(fw.nca_count, 5);
        assert_eq!(fw.detected_version.as_deref(), Some("19.0.1"));
        assert!(fw.summary.contains("5 NCA"));
        assert!(fw.summary.contains("19.0.1"));
    }

    #[test]
    fn test_sony_pup_inspector_ps3_and_vita() {
        let mut ps3_header = [0u8; 32];
        ps3_header[0..5].copy_from_slice(b"SCEUF");
        ps3_header[8..16].copy_from_slice(&1u64.to_be_bytes());
        ps3_header[16..24].copy_from_slice(&49100u64.to_be_bytes());

        let ps3 = inspect_sony_pup_bytes(&ps3_header, "PS3UPDAT.PUP", 200 * 1024 * 1024)
            .expect("PS3 PUP should be detected");
        assert_eq!(ps3.system_id, "ps3");
        assert_eq!(ps3.slot_id, "ps3_firmware");
        assert_eq!(ps3.package_version, 1);
        assert_eq!(ps3.image_version, 49100);

        let mut vita_header = [0u8; 32];
        vita_header[0..5].copy_from_slice(b"SCEUF");
        vita_header[8..16].copy_from_slice(&1u64.to_le_bytes());
        vita_header[16..24].copy_from_slice(&0x0374_0011u64.to_le_bytes());

        let vita = inspect_sony_pup_bytes(&vita_header, "PSVUPDAT.PUP", 130 * 1024 * 1024)
            .expect("PS Vita PUP should be detected");
        assert_eq!(vita.system_id, "psvita");
        assert_eq!(vita.slot_id, "psvita_firmware");
        assert_eq!(vita.package_version, 1);
        assert_eq!(vita.image_version, 0x0374_0011);

        let font = inspect_sony_pup_bytes(&vita_header, "PSP2UPDAT.PUP", 20 * 1024 * 1024)
            .expect("PS Vita font PUP should be detected");
        assert_eq!(font.system_id, "psvita");
        assert_eq!(font.slot_id, "psvita_font");
        assert_eq!(font.package_version, 1);
        assert_eq!(font.image_version, 0x0374_0011);

        assert!(inspect_sony_pup_bytes(b"NOT_A_PUP_HEADER_AT_ALL_1234", "PS3UPDAT.PUP", 100).is_none());
    }

    #[test]
    fn test_ps2_romver_inspector_handles_empty_and_short_input() {
        assert!(inspect_ps2_romver_bytes(&[]).is_none());
        assert!(inspect_ps2_romver_bytes(b"short").is_none());
        assert!(inspect_ps2_romver_bytes(b"1234567890123").is_none());
    }

    #[test]
    fn test_identify_bios_file_normalizes_target_system_case() {
        let tmp = std::env::temp_dir().join(format!(
            "romvault_test_bios_case_{}.bin",
            uuid::Uuid::new_v4()
        ));
        fs::write(&tmp, vec![0u8; 16384]).unwrap();
        let hashes = compute_hashes_streaming(&tmp).unwrap();

        let ident = identify_bios_file(
            "gba_bios.bin",
            &tmp,
            &hashes,
            Some("GBA"),
            Some("gba_bios"),
        )
        .expect("Targeted BIOS upload with uppercase system_id should still match");
        let _ = fs::remove_file(&tmp);

        assert_eq!(ident.system_id, "gba");
        assert_eq!(ident.slot_id, "gba_bios");
    }

    #[test]
    fn test_scan_bios_dir_never_deletes_duplicate_slot_files() {
        let tmp_dir = std::env::temp_dir().join(format!(
            "romvault_test_bios_scan_{}",
            uuid::Uuid::new_v4()
        ));
        fs::create_dir_all(&tmp_dir).unwrap();

        let file1 = tmp_dir.join("gba_bios_a.bin");
        let file2 = tmp_dir.join("gba_bios_b.bin");
        fs::write(&file1, vec![1u8; 16384]).unwrap();
        fs::write(&file2, vec![2u8; 16384]).unwrap();

        let conn = Connection::open_in_memory().unwrap();
        conn.execute_batch(
            "CREATE TABLE bios_files (
                id INTEGER PRIMARY KEY AUTOINCREMENT,
                system_id TEXT NOT NULL,
                slot_id TEXT NOT NULL,
                kind TEXT NOT NULL DEFAULT 'bios',
                filename TEXT NOT NULL,
                stored_path TEXT NOT NULL UNIQUE,
                file_size INTEGER NOT NULL DEFAULT 0,
                md5 TEXT NOT NULL DEFAULT '',
                sha1 TEXT NOT NULL DEFAULT '',
                crc32 TEXT NOT NULL DEFAULT '',
                detected_name TEXT NOT NULL DEFAULT '',
                detected_version TEXT,
                detected_region TEXT,
                detected_languages TEXT,
                extra_info TEXT,
                verification_status TEXT NOT NULL DEFAULT 'present',
                uploaded_by TEXT,
                created_at TEXT NOT NULL,
                updated_at TEXT NOT NULL
            );",
        )
        .unwrap();

        let h1 = compute_hashes_streaming(&file1).unwrap();
        let h2 = compute_hashes_streaming(&file2).unwrap();
        let ident = IdentifiedBios {
            system_id: "gba".to_string(),
            slot_id: "gba_bios".to_string(),
            kind: "bios".to_string(),
            detected_name: "GBA BIOS".to_string(),
            detected_version: None,
            detected_region: None,
            detected_languages: None,
            extra_info: None,
            verification_status: "present".to_string(),
        };

        // Scan mode: remove_replaced_file = false must NEVER delete file1 when indexing file2
        upsert_bios_record(&conn, &ident, "gba_bios_a.bin", &file1, &h1, None, false).unwrap();
        upsert_bios_record(&conn, &ident, "gba_bios_b.bin", &file2, &h2, None, false).unwrap();

        assert!(
            file1.exists(),
            "scan mode must never delete existing BIOS file on disk"
        );
        assert!(
            file2.exists(),
            "second BIOS file must also remain on disk"
        );

        let _ = fs::remove_dir_all(&tmp_dir);
    }
}
