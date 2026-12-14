import React, { useCallback, useEffect, useRef, useState } from 'react';
import {
  Activity,
  AlertTriangle,
  Award,
  Camera,
  Check,
  CheckCircle2,
  Clock,
  Copy,
  Cpu,
  Crown,
  Dice5,
  Download,
  ExternalLink,
  Eye,
  EyeOff,
  Fingerprint,
  Gamepad2,
  Globe,
  Image as ImageIcon,
  KeyRound,
  Library,
  Link2,
  Loader2,
  Lock,
  Mail,
  Palette,
  Pencil,
  Plus,
  RefreshCw,
  Save,
  Search,
  Shield,
  ShieldAlert,
  ShieldCheck,
  Smartphone,
  Sparkles,
  Trash2,
  Trophy,
  UploadCloud,
  User as UserIcon,
} from 'lucide-react';
import { api } from '../api';
import type {
  ConsoleSummary,
  OidcPublicStatus,
  PasskeyInfo,
  ProfileMediaItem,
  ProfileMediaLibraryResponse,
  TotpSetupResponse,
  UserProfile,
  UserProfileBadge,
} from '../types';
import { createPasskeyCredential, isWebAuthnSupported } from '../webauthn';
import { ConsoleArtwork } from './ConsoleArtwork';
import {
  ACCENT_COLORS,
  AVATAR_PRESETS,
  BANNER_PRESETS,
  findBannerPreset,
  ProfileAvatar,
  ProfileBannerBackground,
  renderPresetAvatarSvg,
} from './ProfileAvatar';

interface Props {
  consoles?: ConsoleSummary[];
  oidc?: OidcPublicStatus;
  onProfileChanged?: (profile: UserProfile) => void;
}

type ProfileTab = 'customize' | 'security' | 'activity';
type AvatarSourceTab = 'presets' | 'dicebear' | 'library' | 'search';
type BannerSourceTab = 'presets' | 'library' | 'search' | 'upload';

const DICEBEAR_STYLES: { style: string; label: string }[] = [
  { style: 'pixel-art', label: 'Pixel Art' },
  { style: 'bottts', label: 'Robots' },
  { style: 'adventurer', label: 'Adventurer' },
  { style: 'lorelei', label: 'Lorelei' },
  { style: 'fun-emoji', label: 'Fun Emoji' },
  { style: 'thumbs', label: 'Thumbs' },
  { style: 'identicon', label: 'Identicon' },
  { style: 'shapes', label: 'Shapes' },
];

const BANNER_SEARCH_SUGGESTIONS = [
  'Zelda',
  'Pokémon',
  'Mario',
  'Metroid',
  'Final Fantasy',
  'Sonic',
  'Hollow Knight',
];

function buildDiceBearItems(seedRaw: string): ProfileMediaItem[] {
  const base = seedRaw.trim() || 'RomVault';
  const enc = encodeURIComponent(base);
  const encAlt = encodeURIComponent(`${base}-retro`);
  return [
    ...DICEBEAR_STYLES.map(({ style, label }) => ({
      url: `https://api.dicebear.com/9.x/${style}/png?seed=${enc}&size=256`,
      label,
      source: 'DiceBear',
      kind: 'avatar',
    })),
    ...DICEBEAR_STYLES.slice(0, 4).map(({ style, label }) => ({
      url: `https://api.dicebear.com/9.x/${style}/png?seed=${encAlt}&size=256`,
      label: `${label} #2`,
      source: 'DiceBear',
      kind: 'avatar',
    })),
  ];
}

function formatDateTime(iso: string | null): string {
  if (!iso) return 'Jamais';
  try {
    return new Date(iso).toLocaleString('fr-FR', {
      day: '2-digit',
      month: 'short',
      year: 'numeric',
      hour: '2-digit',
      minute: '2-digit',
    });
  } catch {
    return iso;
  }
}

function formatNumber(n: number): string {
  return n.toLocaleString('fr-FR');
}

function formatActionLabel(action: string): { label: string; color: string } {
  switch (action) {
    case 'login':
      return { label: 'Connexion', color: 'bg-cyan-500/15 text-cyan-300 border-cyan-500/30' };
    case 'login_totp':
      return {
        label: 'Connexion 2FA',
        color: 'bg-emerald-500/15 text-emerald-300 border-emerald-500/30',
      };
    case 'login_recovery_code':
      return {
        label: 'Connexion (code secours)',
        color: 'bg-amber-500/15 text-amber-300 border-amber-500/30',
      };
    case 'login_passkey':
      return {
        label: 'Connexion Passkey',
        color: 'bg-violet-500/15 text-violet-300 border-violet-500/30',
      };
    case 'login_oidc':
      return {
        label: 'Connexion SSO',
        color: 'bg-orange-500/15 text-orange-300 border-orange-500/30',
      };
    case 'oidc_registered':
      return {
        label: 'Compte créé via SSO',
        color: 'bg-orange-500/15 text-orange-300 border-orange-500/30',
      };
    case 'oidc_auto_linked':
    case 'oidc_linked':
      return {
        label: 'SSO associé',
        color: 'bg-orange-500/15 text-orange-300 border-orange-500/30',
      };
    case 'oidc_unlinked':
      return {
        label: 'SSO dissocié',
        color: 'bg-rose-500/15 text-rose-300 border-rose-500/30',
      };
    case 'password_changed':
      return {
        label: 'Mot de passe modifié',
        color: 'bg-amber-500/15 text-amber-300 border-amber-500/30',
      };
    case 'profile_updated':
      return {
        label: 'Profil mis à jour',
        color: 'bg-sky-500/15 text-sky-300 border-sky-500/30',
      };
    case 'profile_avatar_updated':
      return {
        label: 'Avatar mis à jour',
        color: 'bg-violet-500/15 text-violet-300 border-violet-500/30',
      };
    case 'profile_avatar_deleted':
      return {
        label: 'Avatar supprimé',
        color: 'bg-slate-500/15 text-slate-300 border-slate-500/30',
      };
    case 'profile_banner_updated':
      return {
        label: 'Bannière mise à jour',
        color: 'bg-fuchsia-500/15 text-fuchsia-300 border-fuchsia-500/30',
      };
    case 'profile_banner_deleted':
      return {
        label: 'Bannière supprimée',
        color: 'bg-slate-500/15 text-slate-300 border-slate-500/30',
      };
    case 'totp_enabled':
      return {
        label: '2FA activée',
        color: 'bg-emerald-500/15 text-emerald-300 border-emerald-500/30',
      };
    case 'totp_disabled':
      return {
        label: '2FA désactivée',
        color: 'bg-rose-500/15 text-rose-300 border-rose-500/30',
      };
    case 'passkey_added':
      return {
        label: 'Passkey ajoutée',
        color: 'bg-violet-500/15 text-violet-300 border-violet-500/30',
      };
    case 'passkey_deleted':
      return {
        label: 'Passkey révoquée',
        color: 'bg-rose-500/15 text-rose-300 border-rose-500/30',
      };
    case 'download_rom':
    case 'download_extra':
      return {
        label: 'Téléchargement ROM',
        color: 'bg-emerald-500/15 text-emerald-300 border-emerald-500/30',
      };
    case 'import_rom':
      return {
        label: 'Import ROM',
        color: 'bg-indigo-500/15 text-indigo-300 border-indigo-500/30',
      };
    case 'upload_bios':
      return {
        label: 'Upload BIOS',
        color: 'bg-teal-500/15 text-teal-300 border-teal-500/30',
      };
    case 'edit_metadata':
    case 'edit_media':
    case 'scrape_game':
      return {
        label: 'Édition / Scraping',
        color: 'bg-purple-500/15 text-purple-300 border-purple-500/30',
      };
    default:
      return {
        label: action,
        color: 'bg-white/10 text-slate-300 border-white/15',
      };
  }
}

function getTierStyle(tier: string, unlocked: boolean): {
  label: string;
  badgeBg: string;
  border: string;
  iconColor: string;
} {
  if (!unlocked) {
    return {
      label: 'Verrouillé',
      badgeBg: 'bg-slate-800/80 text-slate-400 border-white/10',
      border: 'border-white/8 bg-white/[0.02]',
      iconColor: 'text-slate-500',
    };
  }
  switch (tier) {
    case 'platinum':
      return {
        label: 'Platine',
        badgeBg: 'bg-cyan-500/20 text-cyan-200 border-cyan-400/40',
        border: 'border-cyan-400/35 bg-gradient-to-br from-cyan-500/10 to-violet-500/10',
        iconColor: 'text-cyan-300',
      };
    case 'gold':
      return {
        label: 'Or',
        badgeBg: 'bg-amber-500/20 text-amber-200 border-amber-400/40',
        border: 'border-amber-400/35 bg-gradient-to-br from-amber-500/10 to-yellow-500/5',
        iconColor: 'text-amber-300',
      };
    case 'silver':
      return {
        label: 'Argent',
        badgeBg: 'bg-slate-300/15 text-slate-200 border-slate-300/35',
        border: 'border-slate-300/25 bg-gradient-to-br from-slate-300/10 to-slate-500/5',
        iconColor: 'text-slate-200',
      };
    default:
      return {
        label: 'Bronze',
        badgeBg: 'bg-orange-500/20 text-orange-200 border-orange-400/35',
        border: 'border-orange-400/30 bg-gradient-to-br from-orange-500/10 to-amber-900/10',
        iconColor: 'text-orange-300',
      };
  }
}

function renderBadgeIcon(icon: string, className: string) {
  switch (icon) {
    case 'shield':
      return <ShieldCheck className={className} />;
    case 'fingerprint':
      return <Fingerprint className={className} />;
    case 'upload':
      return <UploadCloud className={className} />;
    case 'download':
      return <Download className={className} />;
    case 'sparkles':
      return <Sparkles className={className} />;
    case 'trophy':
      return <Trophy className={className} />;
    case 'crown':
      return <Crown className={className} />;
    default:
      return <Award className={className} />;
  }
}

function drawRoundedRect(
  ctx: CanvasRenderingContext2D,
  x: number,
  y: number,
  w: number,
  h: number,
  r: number
) {
  ctx.beginPath();
  ctx.moveTo(x + r, y);
  ctx.lineTo(x + w - r, y);
  ctx.quadraticCurveTo(x + w, y, x + w, y + r);
  ctx.lineTo(x + w, y + h - r);
  ctx.quadraticCurveTo(x + w, y + h, x + w - r, y + h);
  ctx.lineTo(x + r, y + h);
  ctx.quadraticCurveTo(x, y + h, x, y + h - r);
  ctx.lineTo(x, y + r);
  ctx.quadraticCurveTo(x, y, x + r, y);
  ctx.closePath();
}

function loadCanvasImage(url: string): Promise<HTMLImageElement | null> {
  return new Promise((resolve) => {
    const img = new Image();
    img.crossOrigin = 'anonymous';
    img.onload = () => resolve(img);
    img.onerror = () => resolve(null);
    img.src = url;
  });
}

export const ProfileView: React.FC<Props> = ({ consoles = [], oidc, onProfileChanged }) => {
  const [profile, setProfile] = useState<UserProfile | null>(null);
  const [passkeys, setPasskeys] = useState<PasskeyInfo[]>([]);
  const [loading, setLoading] = useState(true);
  const [globalError, setGlobalError] = useState<string | null>(null);
  const [activeTab, setActiveTab] = useState<ProfileTab>(() => {
    try {
      const p = new URLSearchParams(window.location.search);
      if (p.get('oidc_linked') || p.get('oidc_link_error')) {
        return 'security';
      }
    } catch {
      // ignore
    }
    return 'customize';
  });

  // Personal info & customization state
  const [displayName, setDisplayName] = useState('');
  const [email, setEmail] = useState('');
  const [bio, setBio] = useState('');
  const [favoriteConsole, setFavoriteConsole] = useState('');
  const [accentColor, setAccentColor] = useState('#7c3aed');
  const [raUsername, setRaUsername] = useState('');
  const [raApiKeyInput, setRaApiKeyInput] = useState('');
  const [showRaApiKey, setShowRaApiKey] = useState(false);
  const [savingRa, setSavingRa] = useState(false);
  const [raMsg, setRaMsg] = useState<{ type: 'ok' | 'err'; text: string } | null>(null);
  const [savingProfile, setSavingProfile] = useState(false);
  const [profileMsg, setProfileMsg] = useState<{ type: 'ok' | 'err'; text: string } | null>(null);

  // Avatar & Banner upload & multi-source state
  const avatarInputRef = useRef<HTMLInputElement | null>(null);
  const bannerInputRef = useRef<HTMLInputElement | null>(null);
  const [mediaBusy, setMediaBusy] = useState<'avatar' | 'banner' | null>(null);
  const [avatarTab, setAvatarTab] = useState<AvatarSourceTab>('presets');
  const [bannerTab, setBannerTab] = useState<BannerSourceTab>('presets');
  const [dicebearSeed, setDicebearSeed] = useState('');
  const [mediaLibrary, setMediaLibrary] = useState<ProfileMediaLibraryResponse>({
    banners: [],
    avatars: [],
  });
  const [mediaLibraryLoaded, setMediaLibraryLoaded] = useState(false);
  const [mediaLibraryLoading, setMediaLibraryLoading] = useState(false);

  const [avatarSearchQuery, setAvatarSearchQuery] = useState('');
  const [avatarSearchResults, setAvatarSearchResults] = useState<ProfileMediaItem[]>([]);
  const [avatarSearchLoading, setAvatarSearchLoading] = useState(false);
  const [avatarSearchDone, setAvatarSearchDone] = useState(false);
  const [avatarCustomUrl, setAvatarCustomUrl] = useState('');

  const [bannerSearchQuery, setBannerSearchQuery] = useState('');
  const [bannerSearchResults, setBannerSearchResults] = useState<ProfileMediaItem[]>([]);
  const [bannerSearchLoading, setBannerSearchLoading] = useState(false);
  const [bannerSearchDone, setBannerSearchDone] = useState(false);
  const [bannerCustomUrl, setBannerCustomUrl] = useState('');

  const [raRefreshing, setRaRefreshing] = useState(false);
  const [exportingCard, setExportingCard] = useState(false);

  // Password change state
  const [currentPassword, setCurrentPassword] = useState('');
  const [newPassword, setNewPassword] = useState('');
  const [confirmPassword, setConfirmPassword] = useState('');
  const [savingPassword, setSavingPassword] = useState(false);
  const [passwordMsg, setPasswordMsg] = useState<{ type: 'ok' | 'err'; text: string } | null>(null);

  // TOTP state
  const [totpSetupData, setTotpSetupData] = useState<TotpSetupResponse | null>(null);
  const [totpVerifyCode, setTotpVerifyCode] = useState('');
  const [recoveryCodes, setRecoveryCodes] = useState<string[] | null>(null);
  const [copiedSecret, setCopiedSecret] = useState(false);
  const [copiedCodes, setCopiedCodes] = useState(false);
  const [totpBusy, setTotpBusy] = useState(false);
  const [totpMsg, setTotpMsg] = useState<{ type: 'ok' | 'err'; text: string } | null>(null);
  const [showDisableTotp, setShowDisableTotp] = useState(false);
  const [disablePassword, setDisablePassword] = useState('');
  const [disableCode, setDisableCode] = useState('');

  // Passkeys state
  const [newKeyLabel, setNewKeyLabel] = useState('');
  const [addingPasskey, setAddingPasskey] = useState(false);
  const [passkeyMsg, setPasskeyMsg] = useState<{ type: 'ok' | 'err'; text: string } | null>(null);
  const webAuthnAvailable = isWebAuthnSupported();

  // OIDC / Authentik Linking state
  const [oidcBusy, setOidcBusy] = useState(false);
  const [oidcMsg, setOidcMsg] = useState<{ type: 'ok' | 'err'; text: string } | null>(null);

  useEffect(() => {
    try {
      const url = new URL(window.location.href);
      const linked = url.searchParams.get('oidc_linked');
      const linkErr = url.searchParams.get('oidc_link_error');
      if (linked || linkErr) {
        if (linked) {
          setOidcMsg({
            type: 'ok',
            text: `Votre compte ${oidc?.provider_name || 'Authentik'} est désormais associé à votre profil RomVault !`,
          });
        } else if (linkErr) {
          setOidcMsg({ type: 'err', text: linkErr });
        }
        url.searchParams.delete('oidc_linked');
        url.searchParams.delete('oidc_link_error');
        window.history.replaceState({}, '', url.pathname + (url.search ? url.search : ''));
      }
    } catch {
      // ignore
    }
  }, [oidc?.provider_name]);

  const syncFormFromProfile = useCallback((p: UserProfile) => {
    setDisplayName(p.display_name || '');
    setEmail(p.email || '');
    setBio(p.bio || '');
    setFavoriteConsole(p.favorite_console || '');
    setAccentColor(p.accent_color || '#7c3aed');
    setRaUsername(p.ra_username || '');
    setDicebearSeed((prev) => (prev ? prev : p.display_name || p.username || 'RomVault'));
  }, []);

  const ensureMediaLibrary = useCallback(async () => {
    if (mediaLibraryLoaded || mediaLibraryLoading) return;
    setMediaLibraryLoading(true);
    try {
      const lib = await api.getProfileMediaLibrary();
      setMediaLibrary(lib);
      setMediaLibraryLoaded(true);
    } catch {
      // ignore transient errors
    } finally {
      setMediaLibraryLoading(false);
    }
  }, [mediaLibraryLoaded, mediaLibraryLoading]);

  useEffect(() => {
    if (avatarTab === 'library' || bannerTab === 'library') {
      ensureMediaLibrary();
    }
  }, [avatarTab, bannerTab, ensureMediaLibrary]);

  const onProfileChangedRef = useRef(onProfileChanged);
  onProfileChangedRef.current = onProfileChanged;

  const loadAll = useCallback(async () => {
    setGlobalError(null);
    try {
      const [p, keys] = await Promise.all([api.getProfile(), api.listPasskeys()]);
      setProfile(p);
      setPasskeys(keys);
      syncFormFromProfile(p);
      onProfileChangedRef.current?.(p);
    } catch (err) {
      setGlobalError(err instanceof Error ? err.message : 'Erreur de chargement du profil');
    } finally {
      setLoading(false);
    }
  }, [syncFormFromProfile]);

  useEffect(() => {
    loadAll();
  }, [loadAll]);

  const handleSaveProfile = async (e: React.FormEvent) => {
    e.preventDefault();
    setProfileMsg(null);
    setSavingProfile(true);
    try {
      const updated = await api.updateProfile({
        display_name: displayName.trim() || null,
        email: email.trim() || null,
        bio: bio.trim() || null,
        favorite_console: favoriteConsole || null,
        accent_color: accentColor || null,
        ra_username: raUsername.trim() || null,
      });
      setProfile(updated);
      syncFormFromProfile(updated);
      onProfileChanged?.(updated);
      setProfileMsg({
        type: 'ok',
        text: 'Profil et personnalisation enregistrés avec succès.',
      });
    } catch (err) {
      setProfileMsg({
        type: 'err',
        text: err instanceof Error ? err.message : 'Erreur lors de la sauvegarde',
      });
    } finally {
      setSavingProfile(false);
    }
  };

  const handleSelectAvatarPreset = async (presetId: string) => {
    if (!profile) return;
    setMediaBusy('avatar');
    setProfileMsg(null);
    try {
      const updated = await api.updateProfile({
        display_name: displayName.trim() || null,
        email: email.trim() || null,
        bio: bio.trim() || null,
        favorite_console: favoriteConsole || null,
        accent_color: accentColor || null,
        ra_username: raUsername.trim() || null,
        avatar_preset: presetId,
      });
      setProfile(updated);
      onProfileChanged?.(updated);
      setProfileMsg({ type: 'ok', text: 'Avatar rétro appliqué !' });
    } catch (err) {
      setProfileMsg({
        type: 'err',
        text: err instanceof Error ? err.message : "Impossible d'appliquer cet avatar",
      });
    } finally {
      setMediaBusy(null);
    }
  };

  const handleUploadAvatar = async (e: React.ChangeEvent<HTMLInputElement>) => {
    const file = e.target.files?.[0];
    e.target.value = '';
    if (!file) return;
    setMediaBusy('avatar');
    setProfileMsg(null);
    try {
      const updated = await api.uploadProfileAvatar(file);
      setProfile(updated);
      onProfileChanged?.(updated);
      setProfileMsg({ type: 'ok', text: 'Avatar personnalisé téléversé !' });
    } catch (err) {
      setProfileMsg({
        type: 'err',
        text: err instanceof Error ? err.message : "Échec de l'envoi de l'avatar",
      });
    } finally {
      setMediaBusy(null);
    }
  };

  const handleDeleteAvatar = async () => {
    setMediaBusy('avatar');
    setProfileMsg(null);
    try {
      const updated = await api.deleteProfileAvatar();
      setProfile(updated);
      onProfileChanged?.(updated);
      setProfileMsg({ type: 'ok', text: 'Avatar réinitialisé aux initiales.' });
    } catch (err) {
      setProfileMsg({
        type: 'err',
        text: err instanceof Error ? err.message : "Impossible de supprimer l'avatar",
      });
    } finally {
      setMediaBusy(null);
    }
  };

  const handleSelectBannerPreset = async (presetId: string) => {
    if (!profile) return;
    setMediaBusy('banner');
    setProfileMsg(null);
    try {
      const updated = await api.updateProfile({
        display_name: displayName.trim() || null,
        email: email.trim() || null,
        bio: bio.trim() || null,
        favorite_console: favoriteConsole || null,
        accent_color: accentColor || null,
        ra_username: raUsername.trim() || null,
        banner_preset: presetId,
      });
      setProfile(updated);
      onProfileChanged?.(updated);
      setProfileMsg({ type: 'ok', text: 'Thème de bannière appliqué !' });
    } catch (err) {
      setProfileMsg({
        type: 'err',
        text: err instanceof Error ? err.message : "Impossible d'appliquer cette bannière",
      });
    } finally {
      setMediaBusy(null);
    }
  };

  const handleUploadBanner = async (e: React.ChangeEvent<HTMLInputElement>) => {
    const file = e.target.files?.[0];
    e.target.value = '';
    if (!file) return;
    setMediaBusy('banner');
    setProfileMsg(null);
    try {
      const updated = await api.uploadProfileBanner(file);
      setProfile(updated);
      onProfileChanged?.(updated);
      setProfileMsg({ type: 'ok', text: 'Bannière personnalisée téléversée !' });
    } catch (err) {
      setProfileMsg({
        type: 'err',
        text: err instanceof Error ? err.message : "Échec de l'envoi de la bannière",
      });
    } finally {
      setMediaBusy(null);
    }
  };

  const handleDeleteBanner = async () => {
    setMediaBusy('banner');
    setProfileMsg(null);
    try {
      const updated = await api.deleteProfileBanner();
      setProfile(updated);
      onProfileChanged?.(updated);
      setProfileMsg({ type: 'ok', text: 'Bannière réinitialisée au thème par défaut.' });
    } catch (err) {
      setProfileMsg({
        type: 'err',
        text: err instanceof Error ? err.message : 'Impossible de supprimer la bannière',
      });
    } finally {
      setMediaBusy(null);
    }
  };

  const handleApplyAvatarUrl = async (url: string) => {
    const trimmed = url.trim();
    if (!trimmed) return;
    setMediaBusy('avatar');
    setProfileMsg(null);
    try {
      const updated = await api.setProfileAvatarFromUrl(trimmed);
      setProfile(updated);
      onProfileChanged?.(updated);
      setAvatarCustomUrl('');
      setProfileMsg({ type: 'ok', text: 'Avatar appliqué et sauvegardé sur votre profil !' });
    } catch (err) {
      setProfileMsg({
        type: 'err',
        text: err instanceof Error ? err.message : "Impossible d'appliquer cet avatar",
      });
    } finally {
      setMediaBusy(null);
    }
  };

  const handleApplyBannerUrl = async (url: string) => {
    const trimmed = url.trim();
    if (!trimmed) return;
    setMediaBusy('banner');
    setProfileMsg(null);
    try {
      const updated = await api.setProfileBannerFromUrl(trimmed);
      setProfile(updated);
      onProfileChanged?.(updated);
      setBannerCustomUrl('');
      setProfileMsg({ type: 'ok', text: 'Bannière appliquée et sauvegardée sur votre profil !' });
    } catch (err) {
      setProfileMsg({
        type: 'err',
        text: err instanceof Error ? err.message : "Impossible d'appliquer cette bannière",
      });
    } finally {
      setMediaBusy(null);
    }
  };

  const handleSearchAvatarMedia = async (queryOverride?: string) => {
    const q = (queryOverride ?? avatarSearchQuery).trim();
    if (q.length < 2) return;
    setAvatarSearchLoading(true);
    setAvatarSearchDone(false);
    try {
      const res = await api.searchProfileMedia('avatar', q);
      // Exclude DiceBear items in the game search tab since DiceBear has its own dedicated tab
      setAvatarSearchResults(res.items.filter((i) => i.source !== 'DiceBear'));
      setAvatarSearchDone(true);
    } catch (err) {
      setProfileMsg({
        type: 'err',
        text: err instanceof Error ? err.message : 'Erreur lors de la recherche en ligne',
      });
    } finally {
      setAvatarSearchLoading(false);
    }
  };

  const handleSearchBannerMedia = async (queryOverride?: string) => {
    const q = (queryOverride ?? bannerSearchQuery).trim();
    if (q.length < 2) return;
    if (queryOverride !== undefined) {
      setBannerSearchQuery(queryOverride);
    }
    setBannerSearchLoading(true);
    setBannerSearchDone(false);
    try {
      const res = await api.searchProfileMedia('banner', q);
      setBannerSearchResults(res.items);
      setBannerSearchDone(true);
    } catch (err) {
      setProfileMsg({
        type: 'err',
        text: err instanceof Error ? err.message : 'Erreur lors de la recherche de bannières',
      });
    } finally {
      setBannerSearchLoading(false);
    }
  };

  const handleRandomizeDicebear = () => {
    const words = [
      'Retro',
      'Pixel',
      'Arcade',
      'Vault',
      'Neon',
      'Chrono',
      'Zelda',
      'Sonic',
      'Metroid',
      'Kirby',
      'Star',
      'Nova',
    ];
    const word = words[Math.floor(Math.random() * words.length)];
    const num = Math.floor(100 + Math.random() * 900);
    setDicebearSeed(`${word}-${num}`);
  };

  const handleSaveRaConfig = async (e: React.FormEvent) => {
    e.preventDefault();
    setRaMsg(null);
    setSavingRa(true);
    try {
      const updated = await api.updateProfile({
        display_name: displayName.trim() || null,
        email: email.trim() || null,
        bio: bio.trim() || null,
        favorite_console: favoriteConsole || null,
        accent_color: accentColor || null,
        ra_username: raUsername.trim() || null,
        ra_api_key: raApiKeyInput.trim() || undefined,
      });
      setProfile(updated);
      syncFormFromProfile(updated);
      setRaApiKeyInput('');
      setShowRaApiKey(false);
      onProfileChangedRef.current?.(updated);
      setRaMsg({
        type: 'ok',
        text: updated.ra_summary.ra_linked
          ? `Compte RetroAchievements @${updated.ra_summary.ra_username} synchronisé avec succès !`
          : 'Configuration RetroAchievements enregistrée.',
      });
    } catch (err) {
      setRaMsg({
        type: 'err',
        text: err instanceof Error ? err.message : 'Erreur lors de la sauvegarde RetroAchievements',
      });
    } finally {
      setSavingRa(false);
    }
  };

  const handleClearRaApiKey = async () => {
    if (!window.confirm('Supprimer votre clé API RetroAchievements enregistrée ?')) return;
    setRaMsg(null);
    setSavingRa(true);
    try {
      const updated = await api.updateProfile({
        display_name: displayName.trim() || null,
        email: email.trim() || null,
        bio: bio.trim() || null,
        favorite_console: favoriteConsole || null,
        accent_color: accentColor || null,
        ra_username: raUsername.trim() || null,
        clear_ra_api_key: true,
      });
      setProfile(updated);
      syncFormFromProfile(updated);
      setRaApiKeyInput('');
      setShowRaApiKey(false);
      onProfileChangedRef.current?.(updated);
      setRaMsg({
        type: 'ok',
        text: 'Clé API RetroAchievements supprimée de votre profil.',
      });
    } catch (err) {
      setRaMsg({
        type: 'err',
        text: err instanceof Error ? err.message : 'Impossible de supprimer la clé API',
      });
    } finally {
      setSavingRa(false);
    }
  };

  const handleRefreshRa = async () => {
    setRaRefreshing(true);
    try {
      const summary = await api.refreshProfileRa();
      setProfile((prev) => {
        if (!prev) return prev;
        const next = { ...prev, ra_summary: summary };
        onProfileChangedRef.current?.(next);
        return next;
      });
    } catch {
      // ignore transient errors
    } finally {
      setRaRefreshing(false);
    }
  };

  const handleExportGamerCard = async () => {
    if (!profile) return;
    setExportingCard(true);
    try {
      const W = 900;
      const H = 420;
      const canvas = document.createElement('canvas');
      canvas.width = W;
      canvas.height = H;
      const ctx = canvas.getContext('2d');
      if (!ctx) {
        throw new Error('Contexte graphique 2D indisponible');
      }

      const accent = profile.accent_color || '#7c3aed';
      const bannerMeta = findBannerPreset(profile.banner_url);

      // Base background
      ctx.fillStyle = '#090d18';
      ctx.fillRect(0, 0, W, H);

      // Banner region (top 220px)
      ctx.save();
      drawRoundedRect(ctx, 0, 0, W, 230, 0);
      ctx.clip();

      let bannerImg: HTMLImageElement | null = null;
      if (profile.banner_url && !profile.banner_url.startsWith('preset:')) {
        bannerImg = await loadCanvasImage(profile.banner_url);
      }

      if (bannerImg) {
        const scale = Math.max(W / bannerImg.width, 230 / bannerImg.height);
        const dw = bannerImg.width * scale;
        const dh = bannerImg.height * scale;
        ctx.drawImage(bannerImg, (W - dw) / 2, (230 - dh) / 2, dw, dh);
      } else {
        const grad = ctx.createLinearGradient(0, 0, W, 230);
        grad.addColorStop(0, bannerMeta.canvasStops[0]);
        grad.addColorStop(0.5, bannerMeta.canvasStops[1]);
        grad.addColorStop(1, bannerMeta.canvasStops[2]);
        ctx.fillStyle = grad;
        ctx.fillRect(0, 0, W, 230);

        // Retro grid lines
        ctx.strokeStyle = bannerMeta.gridColor;
        ctx.lineWidth = 1;
        for (let gx = 0; gx < W; gx += 36) {
          ctx.beginPath();
          ctx.moveTo(gx, 0);
          ctx.lineTo(gx, 230);
          ctx.stroke();
        }
        for (let gy = 0; gy < 230; gy += 36) {
          ctx.beginPath();
          ctx.moveTo(0, gy);
          ctx.lineTo(W, gy);
          ctx.stroke();
        }
      }

      // Dark bottom vignette over banner
      const vig = ctx.createLinearGradient(0, 60, 0, 230);
      vig.addColorStop(0, 'rgba(9, 13, 24, 0.12)');
      vig.addColorStop(1, 'rgba(9, 13, 24, 0.96)');
      ctx.fillStyle = vig;
      ctx.fillRect(0, 0, W, 230);
      ctx.restore();

      // Top-left RomVault watermark
      ctx.fillStyle = 'rgba(255,255,255,0.85)';
      ctx.font = 'bold 14px system-ui, -apple-system, sans-serif';
      ctx.fillText('ROMVAULT • GAMER CARD', 32, 34);

      // Top-right RetroAchievements frosted card
      const ra = profile.ra_summary;
      ctx.save();
      drawRoundedRect(ctx, W - 320, 22, 288, 126, 16);
      ctx.fillStyle = 'rgba(9, 13, 24, 0.76)';
      ctx.fill();
      ctx.strokeStyle = 'rgba(251, 191, 36, 0.45)';
      ctx.lineWidth = 1.5;
      ctx.stroke();

      ctx.fillStyle = '#fbbf24';
      ctx.font = 'bold 12px system-ui, sans-serif';
      ctx.fillText('RETROACHIEVEMENTS', W - 300, 46);

      ctx.fillStyle = '#ffffff';
      ctx.font = 'bold 28px system-ui, sans-serif';
      const ptsLabel = ra.ra_linked
        ? `${formatNumber(ra.total_points)} pts`
        : `${formatNumber(ra.library_ra_points)} pts`;
      ctx.fillText(ptsLabel, W - 300, 82);

      ctx.fillStyle = '#cbd5e1';
      ctx.font = '13px system-ui, sans-serif';
      if (ra.ra_linked) {
        const rankTxt = ra.rank ? `Rang #${formatNumber(ra.rank)}` : 'Compte lié';
        ctx.fillText(
          `${formatNumber(ra.awarded_achievements)} succès • ${rankTxt}`,
          W - 300,
          106
        );
        ctx.fillStyle = '#94a3b8';
        ctx.font = '11px system-ui, sans-serif';
        ctx.fillText(
          `Bibliothèque : ${formatNumber(ra.library_ra_games)} jeux RA`,
          W - 300,
          130
        );
      } else {
        ctx.fillText(
          `${formatNumber(ra.library_ra_games)} jeux • ${formatNumber(ra.library_ra_achievements)} succès`,
          W - 300,
          106
        );
        ctx.fillStyle = '#94a3b8';
        ctx.font = '11px system-ui, sans-serif';
        ctx.fillText('Disponibles dans le Vault', W - 300, 130);
      }
      ctx.restore();

      // Avatar box (overlapping banner)
      const avX = 36;
      const avY = 144;
      const avS = 112;
      ctx.save();
      drawRoundedRect(ctx, avX, avY, avS, avS, 22);
      ctx.fillStyle = '#0f172a';
      ctx.fill();
      ctx.clip();

      let avatarImg: HTMLImageElement | null = null;
      if (profile.avatar_url && !profile.avatar_url.startsWith('preset:')) {
        avatarImg = await loadCanvasImage(profile.avatar_url);
      }

      if (avatarImg) {
        const scale = Math.max(avS / avatarImg.width, avS / avatarImg.height);
        const dw = avatarImg.width * scale;
        const dh = avatarImg.height * scale;
        ctx.drawImage(avatarImg, avX + (avS - dw) / 2, avY + (avS - dh) / 2, dw, dh);
      } else {
        const avGrad = ctx.createLinearGradient(avX, avY, avX + avS, avY + avS);
        avGrad.addColorStop(0, accent);
        avGrad.addColorStop(1, '#0f172a');
        ctx.fillStyle = avGrad;
        ctx.fillRect(avX, avY, avS, avS);
        const label = (profile.display_name || profile.username).trim();
        const initials = label.slice(0, 2).toUpperCase();
        ctx.fillStyle = '#ffffff';
        ctx.font = 'bold 42px system-ui, sans-serif';
        ctx.textAlign = 'center';
        ctx.textBaseline = 'middle';
        ctx.fillText(initials, avX + avS / 2, avY + avS / 2 + 2);
        ctx.textAlign = 'left';
        ctx.textBaseline = 'alphabetic';
      }
      ctx.restore();

      // Avatar border
      drawRoundedRect(ctx, avX, avY, avS, avS, 22);
      ctx.strokeStyle = accent;
      ctx.lineWidth = 3;
      ctx.stroke();

      // User name, handle, rank & bio
      const nameX = avX + avS + 24;
      ctx.fillStyle = '#ffffff';
      ctx.font = 'bold 30px system-ui, sans-serif';
      ctx.fillText((profile.display_name || profile.username).slice(0, 28), nameX, 198);

      ctx.fillStyle = '#94a3b8';
      ctx.font = '15px system-ui, sans-serif';
      const favObj = consoles.find((c) => c.id === profile.favorite_console);
      const subtitle = [
        `@${profile.username}`,
        `Niv. ${profile.stats.rank_level} • ${profile.stats.rank_title}`,
        favObj ? `Console : ${favObj.short_name}` : null,
      ]
        .filter(Boolean)
        .join('   •   ');
      ctx.fillText(subtitle, nameX, 226);

      if (profile.bio) {
        ctx.fillStyle = '#cbd5e1';
        ctx.font = 'italic 14px system-ui, sans-serif';
        const trimmedBio =
          profile.bio.length > 86 ? `${profile.bio.slice(0, 83)}...` : profile.bio;
        ctx.fillText(`« ${trimmedBio} »`, nameX, 254);
      }

      // Bottom stats strip
      const statCards = [
        { label: 'XP TOTAL', value: `${formatNumber(profile.stats.xp)} XP`, color: accent },
        {
          label: 'TÉLÉCHARGEMENTS',
          value: formatNumber(profile.stats.downloads_count),
          color: '#10b981',
        },
        {
          label: 'IMPORTS ROMS',
          value: formatNumber(profile.stats.imports_count),
          color: '#06b6d4',
        },
        {
          label: 'BADGES DÉBLOQUÉS',
          value: `${profile.stats.badges.filter((b) => b.unlocked).length} / ${profile.stats.badges.length}`,
          color: '#f59e0b',
        },
      ];

      const cardY = 296;
      const cardW = 196;
      const cardH = 88;
      const gap = 16;
      statCards.forEach((sc, idx) => {
        const cx = 36 + idx * (cardW + gap);
        drawRoundedRect(ctx, cx, cardY, cardW, cardH, 14);
        ctx.fillStyle = 'rgba(255, 255, 255, 0.04)';
        ctx.fill();
        ctx.strokeStyle = 'rgba(255, 255, 255, 0.1)';
        ctx.lineWidth = 1;
        ctx.stroke();

        ctx.fillStyle = sc.color;
        ctx.fillRect(cx + 14, cardY + 14, 4, 20);

        ctx.fillStyle = '#94a3b8';
        ctx.font = 'bold 11px system-ui, sans-serif';
        ctx.fillText(sc.label, cx + 26, cardY + 29);

        ctx.fillStyle = '#ffffff';
        ctx.font = 'bold 24px system-ui, sans-serif';
        ctx.fillText(sc.value, cx + 16, cardY + 68);
      });

      // Outer border
      drawRoundedRect(ctx, 1, 1, W - 2, H - 2, 16);
      ctx.strokeStyle = `${accent}66`;
      ctx.lineWidth = 2;
      ctx.stroke();

      const dataUrl = canvas.toDataURL('image/png');
      const link = document.createElement('a');
      link.download = `romvault-gamer-card-${profile.username}.png`;
      link.href = dataUrl;
      link.click();
    } catch (err) {
      setProfileMsg({
        type: 'err',
        text: `Impossible d'exporter la Gamer Card : ${
          err instanceof Error ? err.message : 'erreur inconnue'
        }`,
      });
    } finally {
      setExportingCard(false);
    }
  };

  const handleStartOidcLink = async () => {
    setOidcMsg(null);
    setOidcBusy(true);
    try {
      const res = await api.oidcLinkStart();
      window.location.assign(res.url);
    } catch (err) {
      setOidcMsg({
        type: 'err',
        text: err instanceof Error ? err.message : 'Impossible de démarrer la liaison SSO',
      });
      setOidcBusy(false);
    }
  };

  const handleUnlinkOidc = async () => {
    const providerLabel = profile?.oidc_provider || oidc?.provider_name || 'Authentik';
    if (!window.confirm(`Dissocier votre compte ${providerLabel} de RomVault ?`)) return;
    setOidcMsg(null);
    setOidcBusy(true);
    try {
      await api.oidcUnlink();
      setOidcMsg({
        type: 'ok',
        text: `Compte ${providerLabel} dissocié avec succès.`,
      });
      await loadAll();
    } catch (err) {
      setOidcMsg({
        type: 'err',
        text: err instanceof Error ? err.message : 'Impossible de dissocier le compte SSO',
      });
    } finally {
      setOidcBusy(false);
    }
  };

  // Security handlers (preserved intact)
  const handleChangePassword = async (e: React.FormEvent) => {
    e.preventDefault();
    setPasswordMsg(null);
    if (newPassword !== confirmPassword) {
      setPasswordMsg({ type: 'err', text: 'Les nouveaux mots de passe ne correspondent pas.' });
      return;
    }
    if (newPassword.length < 6) {
      setPasswordMsg({
        type: 'err',
        text: 'Le nouveau mot de passe doit contenir au moins 6 caractères.',
      });
      return;
    }
    setSavingPassword(true);
    try {
      await api.changeOwnPassword(currentPassword, newPassword);
      setCurrentPassword('');
      setNewPassword('');
      setConfirmPassword('');
      setPasswordMsg({ type: 'ok', text: 'Mot de passe mis à jour avec succès.' });
      loadAll();
    } catch (err) {
      setPasswordMsg({
        type: 'err',
        text: err instanceof Error ? err.message : 'Impossible de modifier le mot de passe',
      });
    } finally {
      setSavingPassword(false);
    }
  };

  const handleStartTotpSetup = async () => {
    setTotpMsg(null);
    setRecoveryCodes(null);
    setTotpBusy(true);
    try {
      const data = await api.totpSetup();
      setTotpSetupData(data);
      setTotpVerifyCode('');
    } catch (err) {
      setTotpMsg({
        type: 'err',
        text: err instanceof Error ? err.message : "Impossible d'initialiser le TOTP",
      });
    } finally {
      setTotpBusy(false);
    }
  };

  const handleVerifyTotp = async (e: React.FormEvent) => {
    e.preventDefault();
    setTotpMsg(null);
    setTotpBusy(true);
    try {
      const res = await api.totpVerify(totpVerifyCode);
      setRecoveryCodes(res.recovery_codes);
      setTotpSetupData(null);
      setTotpVerifyCode('');
      setTotpMsg({
        type: 'ok',
        text: 'Double authentification activée ! Conservez vos codes de secours en lieu sûr.',
      });
      await loadAll();
    } catch (err) {
      setTotpMsg({
        type: 'err',
        text: err instanceof Error ? err.message : 'Code invalide',
      });
    } finally {
      setTotpBusy(false);
    }
  };

  const handleDisableTotp = async (e: React.FormEvent) => {
    e.preventDefault();
    setTotpMsg(null);
    setTotpBusy(true);
    try {
      await api.totpDisable(disablePassword, disableCode);
      setShowDisableTotp(false);
      setDisablePassword('');
      setDisableCode('');
      setRecoveryCodes(null);
      setTotpMsg({ type: 'ok', text: 'Double authentification désactivée.' });
      await loadAll();
    } catch (err) {
      setTotpMsg({
        type: 'err',
        text: err instanceof Error ? err.message : 'Impossible de désactiver la 2FA',
      });
    } finally {
      setTotpBusy(false);
    }
  };

  const handleCopySecret = async () => {
    if (!totpSetupData) return;
    try {
      await navigator.clipboard.writeText(totpSetupData.secret);
      setCopiedSecret(true);
      setTimeout(() => setCopiedSecret(false), 2000);
    } catch {
      // ignore
    }
  };

  const handleCopyRecoveryCodes = async () => {
    if (!recoveryCodes) return;
    try {
      await navigator.clipboard.writeText(recoveryCodes.join('\n'));
      setCopiedCodes(true);
      setTimeout(() => setCopiedCodes(false), 2000);
    } catch {
      // ignore
    }
  };

  const handleAddPasskey = async (e: React.FormEvent) => {
    e.preventDefault();
    setPasskeyMsg(null);
    if (!webAuthnAvailable) {
      setPasskeyMsg({
        type: 'err',
        text: 'WebAuthn nécessite une connexion HTTPS ou localhost.',
      });
      return;
    }

    const label = newKeyLabel.trim() || 'Clé d’authentification';
    setAddingPasskey(true);
    try {
      const start = await api.passkeyRegisterStart();
      const credential = await createPasskeyCredential(start.options);
      await api.passkeyRegisterFinish(start.challenge_id, label, credential);
      setNewKeyLabel('');
      setPasskeyMsg({ type: 'ok', text: `Clé « ${label} » enregistrée avec succès.` });
      await loadAll();
    } catch (err) {
      setPasskeyMsg({
        type: 'err',
        text: err instanceof Error ? err.message : "Échec de l'enregistrement de la clé",
      });
    } finally {
      setAddingPasskey(false);
    }
  };

  const handleDeletePasskey = async (key: PasskeyInfo) => {
    if (!window.confirm(`Révoquer la clé d'authentification « ${key.label} » ?`)) return;
    setPasskeyMsg(null);
    try {
      await api.deletePasskey(key.id);
      setPasskeyMsg({ type: 'ok', text: `Clé « ${key.label} » révoquée.` });
      await loadAll();
    } catch (err) {
      setPasskeyMsg({
        type: 'err',
        text: err instanceof Error ? err.message : 'Impossible de supprimer cette clé',
      });
    }
  };

  if (loading) {
    return (
      <div className="flex items-center justify-center py-24">
        <div className="w-9 h-9 border-2 border-violet-500/30 border-t-violet-400 rounded-full animate-spin" />
      </div>
    );
  }

  if (!profile) {
    return (
      <div className="glass-card rounded-2xl p-6 text-rose-300">
        {globalError || 'Impossible de charger votre profil.'}
      </div>
    );
  }

  const isAdmin = profile.role === 'admin';
  const accent = profile.accent_color || '#7c3aed';
  const favConsoleObj = consoles.find((c) => c.id === profile.favorite_console) || null;
  const ra = profile.ra_summary;
  const xpProgressPct =
    profile.stats.rank_level >= 6
      ? 100
      : Math.min(100, Math.round((profile.stats.xp / Math.max(1, profile.stats.next_rank_xp)) * 100));
  const unlockedBadgesCount = profile.stats.badges.filter((b) => b.unlocked).length;

  return (
    <div className="space-y-6 max-w-6xl mx-auto">
      {/* Hidden file inputs for quick avatar & banner upload */}
      <input
        ref={avatarInputRef}
        type="file"
        accept="image/png,image/jpeg,image/webp,image/gif"
        onChange={handleUploadAvatar}
        className="hidden"
      />
      <input
        ref={bannerInputRef}
        type="file"
        accept="image/png,image/jpeg,image/webp,image/gif"
        onChange={handleUploadBanner}
        className="hidden"
      />

      {/* 1. CINEMATIC PROFILE HERO BANNER */}
      <section className="glass-card rounded-3xl overflow-hidden border border-white/10 shadow-2xl">
        <div className="relative min-h-[250px] sm:min-h-[280px] group">
          <ProfileBannerBackground
            bannerUrl={profile.banner_url}
            accentColor={accent}
            className="absolute inset-0"
          />

          {/* Top bar over banner: Edit Banner Hover Button + RetroAchievements Frosted Counter */}
          <div className="relative z-10 p-4 sm:p-6 flex flex-col lg:flex-row items-start lg:items-start justify-between gap-4">
            <div className="flex items-center gap-2">
              <button
                type="button"
                onClick={() => {
                  setActiveTab('customize');
                  bannerInputRef.current?.click();
                }}
                disabled={mediaBusy === 'banner'}
                className="inline-flex items-center gap-1.5 px-3 py-1.5 rounded-xl bg-slate-950/65 hover:bg-slate-950/85 backdrop-blur-md border border-white/15 text-xs font-medium text-slate-200 transition cursor-pointer opacity-90 group-hover:opacity-100"
              >
                <ImageIcon className="w-3.5 h-3.5 text-violet-300" />
                {mediaBusy === 'banner' ? 'Envoi...' : 'Modifier la bannière'}
              </button>
              <button
                type="button"
                onClick={handleExportGamerCard}
                disabled={exportingCard}
                className="inline-flex items-center gap-1.5 px-3 py-1.5 rounded-xl bg-slate-950/65 hover:bg-slate-950/85 backdrop-blur-md border border-white/15 text-xs font-medium text-amber-200 transition cursor-pointer"
                title="Télécharger votre Gamer Card rétro en PNG"
              >
                <Download className="w-3.5 h-3.5" />
                {exportingCard ? 'Génération...' : 'Gamer Card PNG'}
              </button>
            </div>

            {/* Integrated RetroAchievements Counter */}
            <div className="w-full lg:w-auto lg:min-w-[320px] rounded-2xl bg-slate-950/70 backdrop-blur-xl border border-amber-400/30 p-3.5 shadow-xl">
              <div className="flex items-center justify-between gap-3 mb-2">
                <div className="flex items-center gap-2">
                  <div className="w-7 h-7 rounded-lg bg-amber-500/20 border border-amber-400/35 flex items-center justify-center text-amber-300">
                    <Trophy className="w-4 h-4" />
                  </div>
                  <div>
                    <div className="text-[11px] font-bold uppercase tracking-wider text-amber-300 leading-none">
                      RetroAchievements
                    </div>
                    <div className="text-[11px] text-slate-400 mt-0.5">
                      {ra.ra_linked && ra.ra_username
                        ? `Lié à @${ra.ra_username}`
                        : ra.ra_username
                        ? `@${ra.ra_username} (non synchronisé)`
                        : 'Statistiques de la bibliothèque'}
                    </div>
                  </div>
                </div>

                <div className="flex items-center gap-1.5">
                  {ra.ra_username && (
                    <a
                      href={`https://retroachievements.org/user/${encodeURIComponent(ra.ra_username)}`}
                      target="_blank"
                      rel="noreferrer"
                      className="p-1.5 rounded-lg bg-white/5 hover:bg-white/15 text-slate-300 hover:text-amber-300 transition"
                      title="Ouvrir le profil RetroAchievements"
                    >
                      <ExternalLink className="w-3.5 h-3.5" />
                    </a>
                  )}
                  <button
                    type="button"
                    onClick={handleRefreshRa}
                    disabled={raRefreshing}
                    className="p-1.5 rounded-lg bg-white/5 hover:bg-white/15 text-slate-300 hover:text-white transition cursor-pointer disabled:opacity-50"
                    title="Rafraîchir les stats RetroAchievements"
                  >
                    <RefreshCw className={`w-3.5 h-3.5 ${raRefreshing ? 'animate-spin' : ''}`} />
                  </button>
                </div>
              </div>

              {ra.ra_linked ? (
                <div className="space-y-2">
                  <div className="flex items-baseline justify-between gap-3">
                    <div>
                      <span className="text-2xl font-extrabold text-white tracking-tight">
                        {formatNumber(ra.total_points)}
                      </span>
                      <span className="text-xs font-semibold text-amber-300 ml-1">pts HC</span>
                      {ra.total_softcore_points > 0 && (
                        <span className="text-[11px] text-slate-400 ml-2">
                          +{formatNumber(ra.total_softcore_points)} SC
                        </span>
                      )}
                    </div>
                    {ra.rank && (
                      <span className="px-2 py-0.5 rounded-full text-[11px] font-bold bg-amber-500/20 text-amber-200 border border-amber-400/35">
                        #{formatNumber(ra.rank)}
                        {ra.total_ranked ? ` / ${formatNumber(ra.total_ranked)}` : ''}
                      </span>
                    )}
                  </div>
                  <div className="flex flex-wrap items-center gap-x-3 gap-y-1 text-[11px] text-slate-300">
                    <span>{formatNumber(ra.awarded_achievements)} succès débloqués</span>
                    {ra.mastered_games > 0 && (
                      <>
                        <span className="text-slate-600">•</span>
                        <span className="text-amber-200">
                          {formatNumber(ra.mastered_games)} maîtrisé{ra.mastered_games > 1 ? 's' : ''}
                        </span>
                      </>
                    )}
                    <span className="text-slate-600">•</span>
                    <span className="text-slate-400">
                      Vault : {formatNumber(ra.library_ra_games)} jeux ({formatNumber(ra.library_ra_points)} pts)
                    </span>
                  </div>
                  {(ra.rich_presence_msg || ra.motto) && (
                    <div className="text-[11px] text-cyan-200/90 truncate pt-1 border-t border-white/10">
                      {ra.rich_presence_msg || ra.motto}
                    </div>
                  )}
                </div>
              ) : (
                <div className="space-y-1.5">
                  <div className="flex items-baseline gap-2">
                    <span className="text-2xl font-extrabold text-white">
                      {formatNumber(ra.library_ra_points)}
                    </span>
                    <span className="text-xs font-semibold text-amber-300">
                      pts disponibles dans le Vault
                    </span>
                  </div>
                  <div className="text-[11px] text-slate-300 flex flex-wrap gap-x-3 gap-y-0.5">
                    <span>{formatNumber(ra.library_ra_games)} jeux compatibles</span>
                    <span className="text-slate-600">•</span>
                    <span>{formatNumber(ra.library_ra_achievements)} succès indexés</span>
                  </div>
                </div>
              )}
            </div>
          </div>

          {/* Bottom Hero Content: Overlapping Avatar + Identity + Favorite Console + Rank/XP */}
          <div className="relative z-10 px-5 sm:px-7 pb-6 pt-6 flex flex-col md:flex-row md:items-end justify-between gap-5">
            <div className="flex flex-col sm:flex-row sm:items-end gap-4 sm:gap-5 min-w-0">
              {/* Avatar with edit trigger */}
              <div className="relative shrink-0 self-start">
                <ProfileAvatar
                  avatarUrl={profile.avatar_url}
                  displayName={profile.display_name}
                  username={profile.username}
                  accentColor={accent}
                  size="xl"
                />
                <button
                  type="button"
                  onClick={() => {
                    setActiveTab('customize');
                    avatarInputRef.current?.click();
                  }}
                  disabled={mediaBusy === 'avatar'}
                  className="absolute -bottom-2 -right-2 p-2 rounded-xl bg-slate-900 hover:bg-slate-800 border border-white/20 text-white shadow-lg transition cursor-pointer"
                  title="Changer d'avatar"
                >
                  <Camera className="w-4 h-4" />
                </button>
              </div>

              {/* Identity & Bio */}
              <div className="min-w-0 space-y-1.5">
                <div className="flex flex-wrap items-center gap-2">
                  <h1 className="text-2xl sm:text-3xl font-extrabold text-white tracking-tight truncate">
                    {profile.display_name || profile.username}
                  </h1>
                  <span
                    className={`inline-flex items-center gap-1 px-2.5 py-0.5 rounded-full text-xs font-semibold border ${
                      isAdmin
                        ? 'bg-violet-500/20 text-violet-200 border-violet-400/40'
                        : 'bg-cyan-500/20 text-cyan-200 border-cyan-400/40'
                    }`}
                  >
                    <Shield className="w-3 h-3" />
                    {isAdmin ? 'Administrateur' : 'Utilisateur'}
                  </span>
                  {favConsoleObj && (
                    <span className="inline-flex items-center gap-1.5 px-2.5 py-0.5 rounded-full text-xs font-semibold bg-slate-950/75 text-slate-100 border border-white/15 backdrop-blur-md">
                      <ConsoleArtwork
                        systemId={favConsoleObj.id}
                        accentColor={favConsoleObj.accent_color}
                        className="w-6 h-4 shrink-0"
                      />
                      {favConsoleObj.short_name}
                    </span>
                  )}
                </div>

                <div className="text-xs sm:text-sm text-slate-300 flex flex-wrap items-center gap-x-2.5 gap-y-1">
                  <span className="font-mono text-slate-200">@{profile.username}</span>
                  <span className="text-slate-500">•</span>
                  <span>Membre depuis le {formatDateTime(profile.created_at)}</span>
                </div>

                {profile.bio && (
                  <p className="text-sm text-slate-200/90 italic max-w-2xl pt-0.5">
                    « {profile.bio} »
                  </p>
                )}
              </div>
            </div>

            {/* Rank & XP Bar */}
            <div className="w-full md:w-72 shrink-0 rounded-2xl bg-slate-950/65 backdrop-blur-md border border-white/12 p-3.5 space-y-2">
              <div className="flex items-center justify-between gap-2">
                <div className="flex items-center gap-2">
                  <span
                    className="w-7 h-7 rounded-lg flex items-center justify-center text-xs font-extrabold text-white shadow"
                    style={{ background: accent }}
                  >
                    N{profile.stats.rank_level}
                  </span>
                  <div>
                    <div className="text-xs font-bold text-white leading-tight">
                      {profile.stats.rank_title}
                    </div>
                    <div className="text-[11px] text-slate-400">
                      {unlockedBadgesCount}/{profile.stats.badges.length} badges
                    </div>
                  </div>
                </div>
                <span className="text-xs font-mono font-bold text-slate-200">
                  {formatNumber(profile.stats.xp)} XP
                </span>
              </div>
              <div className="w-full h-2 rounded-full bg-white/10 overflow-hidden">
                <div
                  className="h-full rounded-full transition-all duration-500"
                  style={{
                    width: `${xpProgressPct}%`,
                    background: `linear-gradient(90deg, ${accent}, #38bdf8)`,
                  }}
                />
              </div>
              <div className="flex items-center justify-between text-[10px] text-slate-400">
                <span>
                  {profile.stats.rank_level >= 6
                    ? 'Rang maximal atteint !'
                    : `Prochain rang : ${formatNumber(profile.stats.next_rank_xp)} XP`}
                </span>
                <span>{xpProgressPct}%</span>
              </div>
            </div>
          </div>
        </div>

        {/* Navigation Tabs Bar */}
        <div className="px-5 sm:px-7 py-3 bg-slate-950/60 border-t border-white/8 flex flex-wrap items-center justify-between gap-3">
          <div className="flex flex-wrap gap-1.5">
            {(
              [
                {
                  id: 'customize' as ProfileTab,
                  label: 'Personnalisation & Gamer Card',
                  icon: <Palette className="w-4 h-4" />,
                },
                {
                  id: 'security' as ProfileTab,
                  label: 'Sécurité & Accès',
                  icon: <ShieldCheck className="w-4 h-4" />,
                },
                {
                  id: 'activity' as ProfileTab,
                  label: 'Activité & Statistiques',
                  icon: <Activity className="w-4 h-4" />,
                },
              ] as const
            ).map((t) => {
              const isActive = activeTab === t.id;
              return (
                <button
                  key={t.id}
                  type="button"
                  onClick={() => setActiveTab(t.id)}
                  className={`inline-flex items-center gap-2 px-3.5 py-2 rounded-xl text-xs sm:text-sm font-semibold transition cursor-pointer border ${
                    isActive
                      ? 'text-white shadow-sm'
                      : 'text-slate-400 hover:text-white hover:bg-white/5 border-transparent'
                  }`}
                  style={
                    isActive
                      ? {
                          backgroundColor: `${accent}26`,
                          borderColor: `${accent}66`,
                        }
                      : undefined
                  }
                >
                  {t.icon}
                  {t.label}
                </button>
              );
            })}
          </div>

          <div className="flex flex-wrap gap-2">
            <div
              className={`inline-flex items-center gap-1.5 px-2.5 py-1 rounded-lg text-[11px] font-medium border ${
                profile.totp_enabled
                  ? 'bg-emerald-500/10 text-emerald-300 border-emerald-500/30'
                  : 'bg-amber-500/10 text-amber-300 border-amber-500/30'
              }`}
            >
              {profile.totp_enabled ? (
                <ShieldCheck className="w-3.5 h-3.5" />
              ) : (
                <ShieldAlert className="w-3.5 h-3.5" />
              )}
              2FA : {profile.totp_enabled ? 'Active' : 'Inactive'}
            </div>
            <div className="inline-flex items-center gap-1.5 px-2.5 py-1 rounded-lg text-[11px] font-medium border bg-cyan-500/10 text-cyan-300 border-cyan-500/30">
              <Fingerprint className="w-3.5 h-3.5" />
              {passkeys.length} {passkeys.length > 1 ? 'Passkeys' : 'Passkey'}
            </div>
          </div>
        </div>
      </section>

      {/* ===================================================================== */}
      {/* TAB 1: PERSONNALISATION & GAMER CARD                                  */}
      {/* ===================================================================== */}
      {activeTab === 'customize' && (
        <div className="space-y-6">
          {profileMsg && (
            <div
              className={`px-4 py-3 rounded-xl text-sm border ${
                profileMsg.type === 'ok'
                  ? 'bg-emerald-500/10 border-emerald-500/30 text-emerald-300'
                  : 'bg-rose-500/10 border-rose-500/30 text-rose-300'
              }`}
            >
              {profileMsg.text}
            </div>
          )}

          {/* Avatar & Banner Pickers */}
          <div className="grid grid-cols-1 lg:grid-cols-2 gap-6">
            {/* Avatar Picker */}
            <section className="glass-card rounded-2xl p-6 space-y-4">
              <div className="flex items-center justify-between gap-2">
                <div>
                  <h2 className="text-base font-bold text-white flex items-center gap-2">
                    <Camera className="w-4 h-4 text-violet-400" />
                    Avatar du profil
                  </h2>
                  <p className="text-xs text-slate-400 mt-0.5">
                    Presets rétro, générateur DiceBear, jaquettes du Vault, recherche en ligne ou fichier local.
                  </p>
                </div>
                <div className="flex items-center gap-1.5">
                  <button
                    type="button"
                    disabled={mediaBusy === 'avatar'}
                    onClick={() => avatarInputRef.current?.click()}
                    className="px-3 py-1.5 rounded-xl bg-violet-600/80 hover:bg-violet-500 text-white text-xs font-semibold inline-flex items-center gap-1.5 transition cursor-pointer disabled:opacity-50"
                  >
                    {mediaBusy === 'avatar' ? (
                      <Loader2 className="w-3.5 h-3.5 animate-spin" />
                    ) : (
                      <UploadCloud className="w-3.5 h-3.5" />
                    )}
                    Importer
                  </button>
                  {profile.avatar_url && (
                    <button
                      type="button"
                      disabled={mediaBusy === 'avatar'}
                      onClick={handleDeleteAvatar}
                      className="p-1.5 rounded-xl bg-rose-500/15 hover:bg-rose-500/25 text-rose-300 border border-rose-500/25 transition cursor-pointer"
                      title="Supprimer l'avatar"
                    >
                      <Trash2 className="w-3.5 h-3.5" />
                    </button>
                  )}
                </div>
              </div>

              {/* Avatar Source Tabs */}
              <div className="flex flex-wrap gap-1.5 border-b border-white/8 pb-3">
                {(
                  [
                    { id: 'presets' as AvatarSourceTab, label: 'Rétro SVG', icon: <Sparkles className="w-3.5 h-3.5" /> },
                    { id: 'dicebear' as AvatarSourceTab, label: 'Générateur', icon: <Dice5 className="w-3.5 h-3.5" /> },
                    { id: 'library' as AvatarSourceTab, label: 'Ma bibliothèque', icon: <Library className="w-3.5 h-3.5" /> },
                    { id: 'search' as AvatarSourceTab, label: 'Recherche / URL', icon: <Globe className="w-3.5 h-3.5" /> },
                  ] as const
                ).map((tab) => {
                  const active = avatarTab === tab.id;
                  return (
                    <button
                      key={tab.id}
                      type="button"
                      onClick={() => setAvatarTab(tab.id)}
                      className={`inline-flex items-center gap-1.5 px-2.5 py-1.5 rounded-lg text-xs font-semibold transition cursor-pointer border ${
                        active
                          ? 'bg-violet-500/20 text-violet-200 border-violet-400/45'
                          : 'bg-white/[0.03] text-slate-400 border-white/8 hover:text-white hover:bg-white/[0.07]'
                      }`}
                    >
                      {tab.icon}
                      {tab.label}
                    </button>
                  );
                })}
              </div>

              {/* Avatar Tab 1: Retro SVG Presets */}
              {avatarTab === 'presets' && (
                <div className="grid grid-cols-4 sm:grid-cols-6 gap-2.5">
                  {AVATAR_PRESETS.map((preset) => {
                    const selected = profile.avatar_url === preset.id;
                    return (
                      <button
                        key={preset.id}
                        type="button"
                        disabled={mediaBusy === 'avatar'}
                        onClick={() => handleSelectAvatarPreset(preset.id)}
                        className={`group flex flex-col items-center gap-1 p-2 rounded-xl border transition cursor-pointer ${
                          selected
                            ? 'bg-violet-500/20 border-violet-400 shadow-md shadow-violet-500/20'
                            : 'bg-white/[0.03] border-white/8 hover:border-white/25 hover:bg-white/[0.06]'
                        }`}
                        title={preset.label}
                      >
                        <div
                          className={`w-11 h-11 rounded-xl bg-gradient-to-br ${preset.bg} border border-white/10 overflow-hidden`}
                        >
                          {renderPresetAvatarSvg(preset.id)}
                        </div>
                        <span className="text-[10px] text-slate-300 truncate w-full text-center">
                          {preset.label}
                        </span>
                      </button>
                    );
                  })}
                </div>
              )}

              {/* Avatar Tab 2: DiceBear Online Generator */}
              {avatarTab === 'dicebear' && (
                <div className="space-y-3">
                  <div className="flex gap-2">
                    <input
                      type="text"
                      value={dicebearSeed}
                      onChange={(e) => setDicebearSeed(e.target.value)}
                      placeholder="Graine / pseudo (ex : Link, Retro99...)"
                      className="flex-1 px-3 py-1.5 rounded-xl bg-slate-950/70 border border-white/10 text-white placeholder-slate-500 text-xs focus:outline-none focus:border-violet-500/60"
                    />
                    <button
                      type="button"
                      onClick={handleRandomizeDicebear}
                      className="px-3 py-1.5 rounded-xl bg-white/8 hover:bg-white/15 border border-white/12 text-slate-200 text-xs font-semibold inline-flex items-center gap-1.5 transition cursor-pointer shrink-0"
                    >
                      <Dice5 className="w-3.5 h-3.5 text-violet-300" />
                      Aléatoire
                    </button>
                  </div>
                  <div className="grid grid-cols-3 sm:grid-cols-4 gap-2.5 max-h-64 overflow-y-auto pr-1">
                    {buildDiceBearItems(dicebearSeed || profile.username).map((item) => (
                      <button
                        key={item.url}
                        type="button"
                        disabled={mediaBusy === 'avatar'}
                        onClick={() => handleApplyAvatarUrl(item.url)}
                        className="group flex flex-col items-center gap-1.5 p-2 rounded-xl bg-white/[0.03] border border-white/8 hover:border-violet-400/60 hover:bg-violet-500/10 transition cursor-pointer disabled:opacity-50"
                        title={`Appliquer ${item.label}`}
                      >
                        <div className="w-14 h-14 rounded-xl bg-slate-900/90 border border-white/10 overflow-hidden">
                          <img
                            src={item.url}
                            alt={item.label}
                            loading="lazy"
                            className="w-full h-full object-cover group-hover:scale-105 transition-transform"
                          />
                        </div>
                        <span className="text-[10px] text-slate-300 truncate w-full text-center">
                          {item.label}
                        </span>
                      </button>
                    ))}
                  </div>
                </div>
              )}

              {/* Avatar Tab 3: Library Media */}
              {avatarTab === 'library' && (
                <div className="space-y-2.5">
                  {mediaLibraryLoading ? (
                    <div className="py-8 flex items-center justify-center gap-2 text-xs text-slate-400">
                      <Loader2 className="w-4 h-4 animate-spin text-violet-400" />
                      Chargement des médias de votre bibliothèque...
                    </div>
                  ) : mediaLibrary.avatars.length === 0 ? (
                    <div className="py-8 text-center text-xs text-slate-400 bg-white/[0.02] rounded-xl border border-white/8">
                      Aucune jaquette ou logo trouvé dans votre bibliothèque. Lancez un scraping pour enrichir vos jeux !
                    </div>
                  ) : (
                    <div className="grid grid-cols-3 sm:grid-cols-4 gap-2.5 max-h-64 overflow-y-auto pr-1">
                      {mediaLibrary.avatars.map((item) => (
                        <button
                          key={item.url}
                          type="button"
                          disabled={mediaBusy === 'avatar'}
                          onClick={() => handleApplyAvatarUrl(item.url)}
                          className="group relative aspect-square rounded-xl overflow-hidden bg-slate-900 border border-white/10 hover:border-violet-400 transition cursor-pointer disabled:opacity-50"
                          title={item.label}
                        >
                          <img
                            src={item.url}
                            alt={item.label}
                            loading="lazy"
                            className="w-full h-full object-cover group-hover:scale-105 transition-transform"
                          />
                          <div className="absolute inset-x-0 bottom-0 bg-gradient-to-t from-slate-950/95 via-slate-950/60 to-transparent px-1.5 py-1">
                            <span className="block text-[10px] text-white truncate">
                              {item.game_title || item.label}
                            </span>
                          </div>
                        </button>
                      ))}
                    </div>
                  )}
                </div>
              )}

              {/* Avatar Tab 4: Online Game Search / Custom URL / Upload */}
              {avatarTab === 'search' && (
                <div className="space-y-3">
                  <div className="flex gap-2">
                    <input
                      type="text"
                      value={avatarSearchQuery}
                      onChange={(e) => setAvatarSearchQuery(e.target.value)}
                      onKeyDown={(e) => {
                        if (e.key === 'Enter') {
                          e.preventDefault();
                          handleSearchAvatarMedia();
                        }
                      }}
                      placeholder="Rechercher un jeu (IGDB, ScreenScraper, Wikipedia...)"
                      className="flex-1 px-3 py-1.5 rounded-xl bg-slate-950/70 border border-white/10 text-white placeholder-slate-500 text-xs focus:outline-none focus:border-violet-500/60"
                    />
                    <button
                      type="button"
                      disabled={avatarSearchLoading || avatarSearchQuery.trim().length < 2}
                      onClick={() => handleSearchAvatarMedia()}
                      className="px-3 py-1.5 rounded-xl bg-violet-600/80 hover:bg-violet-500 text-white text-xs font-semibold inline-flex items-center gap-1.5 transition cursor-pointer disabled:opacity-50 shrink-0"
                    >
                      {avatarSearchLoading ? (
                        <Loader2 className="w-3.5 h-3.5 animate-spin" />
                      ) : (
                        <Search className="w-3.5 h-3.5" />
                      )}
                      Chercher
                    </button>
                  </div>

                  {avatarSearchResults.length > 0 && (
                    <div className="grid grid-cols-3 sm:grid-cols-4 gap-2 max-h-44 overflow-y-auto pr-1">
                      {avatarSearchResults.map((item) => (
                        <button
                          key={item.url}
                          type="button"
                          disabled={mediaBusy === 'avatar'}
                          onClick={() => handleApplyAvatarUrl(item.url)}
                          className="group relative aspect-square rounded-xl overflow-hidden bg-slate-900 border border-white/10 hover:border-violet-400 transition cursor-pointer disabled:opacity-50"
                          title={`${item.label} (${item.source})`}
                        >
                          <img
                            src={item.url}
                            alt={item.label}
                            loading="lazy"
                            className="w-full h-full object-cover group-hover:scale-105 transition-transform"
                          />
                          <div className="absolute top-1 left-1 px-1.5 py-0.5 rounded bg-slate-950/80 text-[9px] font-semibold text-violet-200">
                            {item.source}
                          </div>
                        </button>
                      ))}
                    </div>
                  )}

                  {avatarSearchDone && !avatarSearchLoading && avatarSearchResults.length === 0 && (
                    <div className="text-xs text-slate-400 text-center py-3 bg-white/[0.02] rounded-xl border border-white/8">
                      Aucun résultat de jeu trouvé pour « {avatarSearchQuery} ».
                    </div>
                  )}

                  <div className="pt-2 border-t border-white/8 space-y-2">
                    <label className="block text-[11px] font-medium text-slate-400">
                      Coller une URL d’image (PNG, JPG, WebP, GIF — 8 Mo max)
                    </label>
                    <div className="flex gap-2">
                      <div className="relative flex-1">
                        <Link2 className="w-3.5 h-3.5 text-slate-500 absolute left-3 top-1/2 -translate-y-1/2" />
                        <input
                          type="url"
                          value={avatarCustomUrl}
                          onChange={(e) => setAvatarCustomUrl(e.target.value)}
                          placeholder="https://exemple.com/avatar.png"
                          className="w-full pl-8 pr-3 py-1.5 rounded-xl bg-slate-950/70 border border-white/10 text-white placeholder-slate-500 text-xs focus:outline-none focus:border-violet-500/60"
                        />
                      </div>
                      <button
                        type="button"
                        disabled={mediaBusy === 'avatar' || !avatarCustomUrl.trim()}
                        onClick={() => handleApplyAvatarUrl(avatarCustomUrl)}
                        className="px-3 py-1.5 rounded-xl bg-white/10 hover:bg-white/20 text-white text-xs font-semibold transition cursor-pointer disabled:opacity-50 shrink-0"
                      >
                        Appliquer
                      </button>
                    </div>
                  </div>
                </div>
              )}
            </section>

            {/* Banner Picker */}
            <section className="glass-card rounded-2xl p-6 space-y-4">
              <div className="flex items-center justify-between gap-2">
                <div>
                  <h2 className="text-base font-bold text-white flex items-center gap-2">
                    <ImageIcon className="w-4 h-4 text-fuchsia-400" />
                    Bannière de profil
                  </h2>
                  <p className="text-xs text-slate-400 mt-0.5">
                    Thèmes rétro, fanarts de votre bibliothèque, recherche en ligne ou image personnalisée.
                  </p>
                </div>
                <div className="flex items-center gap-1.5">
                  <button
                    type="button"
                    disabled={mediaBusy === 'banner'}
                    onClick={() => bannerInputRef.current?.click()}
                    className="px-3 py-1.5 rounded-xl bg-fuchsia-600/80 hover:bg-fuchsia-500 text-white text-xs font-semibold inline-flex items-center gap-1.5 transition cursor-pointer disabled:opacity-50"
                  >
                    {mediaBusy === 'banner' ? (
                      <Loader2 className="w-3.5 h-3.5 animate-spin" />
                    ) : (
                      <UploadCloud className="w-3.5 h-3.5" />
                    )}
                    Importer
                  </button>
                  {profile.banner_url && (
                    <button
                      type="button"
                      disabled={mediaBusy === 'banner'}
                      onClick={handleDeleteBanner}
                      className="p-1.5 rounded-xl bg-rose-500/15 hover:bg-rose-500/25 text-rose-300 border border-rose-500/25 transition cursor-pointer"
                      title="Réinitialiser la bannière"
                    >
                      <Trash2 className="w-3.5 h-3.5" />
                    </button>
                  )}
                </div>
              </div>

              {/* Banner Source Tabs */}
              <div className="flex flex-wrap gap-1.5 border-b border-white/8 pb-3">
                {(
                  [
                    { id: 'presets' as BannerSourceTab, label: 'Thèmes rétro', icon: <Palette className="w-3.5 h-3.5" /> },
                    { id: 'library' as BannerSourceTab, label: 'Ma bibliothèque', icon: <Library className="w-3.5 h-3.5" /> },
                    { id: 'search' as BannerSourceTab, label: 'Recherche en ligne', icon: <Globe className="w-3.5 h-3.5" /> },
                    { id: 'upload' as BannerSourceTab, label: 'Upload / URL', icon: <Link2 className="w-3.5 h-3.5" /> },
                  ] as const
                ).map((tab) => {
                  const active = bannerTab === tab.id;
                  return (
                    <button
                      key={tab.id}
                      type="button"
                      onClick={() => setBannerTab(tab.id)}
                      className={`inline-flex items-center gap-1.5 px-2.5 py-1.5 rounded-lg text-xs font-semibold transition cursor-pointer border ${
                        active
                          ? 'bg-fuchsia-500/20 text-fuchsia-200 border-fuchsia-400/45'
                          : 'bg-white/[0.03] text-slate-400 border-white/8 hover:text-white hover:bg-white/[0.07]'
                      }`}
                    >
                      {tab.icon}
                      {tab.label}
                    </button>
                  );
                })}
              </div>

              {/* Banner Tab 1: Retro Themes */}
              {bannerTab === 'presets' && (
                <div className="grid grid-cols-2 sm:grid-cols-4 gap-2.5">
                  {BANNER_PRESETS.map((theme) => {
                    const selected =
                      profile.banner_url === theme.id ||
                      (!profile.banner_url && theme.id === 'preset:nebula_violet');
                    return (
                      <button
                        key={theme.id}
                        type="button"
                        disabled={mediaBusy === 'banner'}
                        onClick={() => handleSelectBannerPreset(theme.id)}
                        className={`relative h-20 rounded-xl overflow-hidden border transition cursor-pointer text-left ${
                          selected
                            ? 'border-white ring-2 ring-fuchsia-400/70'
                            : 'border-white/10 hover:border-white/35'
                        }`}
                      >
                        <ProfileBannerBackground
                          bannerUrl={theme.id}
                          accentColor={accent}
                          className="absolute inset-0"
                        />
                        <div className="absolute bottom-1.5 left-2 right-2 z-10 flex items-center justify-between gap-1">
                          <span className="text-[10px] font-semibold text-white truncate drop-shadow">
                            {theme.label}
                          </span>
                          {selected && <Check className="w-3 h-3 text-emerald-300 shrink-0" />}
                        </div>
                      </button>
                    );
                  })}
                </div>
              )}

              {/* Banner Tab 2: Library Fanarts & Screenshots */}
              {bannerTab === 'library' && (
                <div className="space-y-2.5">
                  {mediaLibraryLoading ? (
                    <div className="py-8 flex items-center justify-center gap-2 text-xs text-slate-400">
                      <Loader2 className="w-4 h-4 animate-spin text-fuchsia-400" />
                      Chargement des fanarts et captures de votre bibliothèque...
                    </div>
                  ) : mediaLibrary.banners.length === 0 ? (
                    <div className="py-8 text-center text-xs text-slate-400 bg-white/[0.02] rounded-xl border border-white/8">
                      Aucun fanart ou capture d’écran trouvé dans votre bibliothèque. Lancez un scraping sur vos jeux !
                    </div>
                  ) : (
                    <div className="grid grid-cols-2 gap-2.5 max-h-64 overflow-y-auto pr-1">
                      {mediaLibrary.banners.map((item) => (
                        <button
                          key={item.url}
                          type="button"
                          disabled={mediaBusy === 'banner'}
                          onClick={() => handleApplyBannerUrl(item.url)}
                          className="group relative aspect-video rounded-xl overflow-hidden bg-slate-900 border border-white/10 hover:border-fuchsia-400 transition cursor-pointer text-left disabled:opacity-50"
                          title={item.label}
                        >
                          <img
                            src={item.url}
                            alt={item.label}
                            loading="lazy"
                            className="w-full h-full object-cover group-hover:scale-105 transition-transform"
                          />
                          <div className="absolute inset-x-0 bottom-0 bg-gradient-to-t from-slate-950/95 via-slate-950/60 to-transparent px-2 py-1.5">
                            <span className="block text-[10px] font-semibold text-white truncate">
                              {item.game_title || item.label}
                            </span>
                          </div>
                        </button>
                      ))}
                    </div>
                  )}
                </div>
              )}

              {/* Banner Tab 3: Online Search + Suggestions */}
              {bannerTab === 'search' && (
                <div className="space-y-3">
                  <div className="flex gap-2">
                    <input
                      type="text"
                      value={bannerSearchQuery}
                      onChange={(e) => setBannerSearchQuery(e.target.value)}
                      onKeyDown={(e) => {
                        if (e.key === 'Enter') {
                          e.preventDefault();
                          handleSearchBannerMedia();
                        }
                      }}
                      placeholder="Rechercher un fanart ou artwork de jeu..."
                      className="flex-1 px-3 py-1.5 rounded-xl bg-slate-950/70 border border-white/10 text-white placeholder-slate-500 text-xs focus:outline-none focus:border-fuchsia-500/60"
                    />
                    <button
                      type="button"
                      disabled={bannerSearchLoading || bannerSearchQuery.trim().length < 2}
                      onClick={() => handleSearchBannerMedia()}
                      className="px-3 py-1.5 rounded-xl bg-fuchsia-600/80 hover:bg-fuchsia-500 text-white text-xs font-semibold inline-flex items-center gap-1.5 transition cursor-pointer disabled:opacity-50 shrink-0"
                    >
                      {bannerSearchLoading ? (
                        <Loader2 className="w-3.5 h-3.5 animate-spin" />
                      ) : (
                        <Search className="w-3.5 h-3.5" />
                      )}
                      Chercher
                    </button>
                  </div>

                  {/* Quick Suggestion Chips */}
                  <div className="flex flex-wrap gap-1.5">
                    {BANNER_SEARCH_SUGGESTIONS.map((chip) => (
                      <button
                        key={chip}
                        type="button"
                        disabled={bannerSearchLoading}
                        onClick={() => handleSearchBannerMedia(chip)}
                        className="px-2.5 py-1 rounded-full bg-white/[0.04] hover:bg-fuchsia-500/20 border border-white/10 hover:border-fuchsia-400/40 text-[11px] text-slate-300 hover:text-fuchsia-200 transition cursor-pointer disabled:opacity-50"
                      >
                        {chip}
                      </button>
                    ))}
                  </div>

                  {bannerSearchResults.length > 0 && (
                    <div className="grid grid-cols-2 gap-2.5 max-h-56 overflow-y-auto pr-1">
                      {bannerSearchResults.map((item) => (
                        <button
                          key={item.url}
                          type="button"
                          disabled={mediaBusy === 'banner'}
                          onClick={() => handleApplyBannerUrl(item.url)}
                          className="group relative aspect-video rounded-xl overflow-hidden bg-slate-900 border border-white/10 hover:border-fuchsia-400 transition cursor-pointer text-left disabled:opacity-50"
                          title={`${item.label} (${item.source})`}
                        >
                          <img
                            src={item.url}
                            alt={item.label}
                            loading="lazy"
                            className="w-full h-full object-cover group-hover:scale-105 transition-transform"
                          />
                          <div className="absolute top-1.5 left-1.5 px-1.5 py-0.5 rounded bg-slate-950/80 text-[9px] font-semibold text-fuchsia-200">
                            {item.source}
                          </div>
                          <div className="absolute inset-x-0 bottom-0 bg-gradient-to-t from-slate-950/95 via-slate-950/50 to-transparent px-2 py-1">
                            <span className="block text-[10px] text-white truncate">
                              {item.label}
                            </span>
                          </div>
                        </button>
                      ))}
                    </div>
                  )}

                  {bannerSearchDone && !bannerSearchLoading && bannerSearchResults.length === 0 && (
                    <div className="text-xs text-slate-400 text-center py-4 bg-white/[0.02] rounded-xl border border-white/8">
                      Aucun fanart trouvé pour « {bannerSearchQuery} ». Essayez un autre titre !
                    </div>
                  )}
                </div>
              )}

              {/* Banner Tab 4: Upload / Custom URL */}
              {bannerTab === 'upload' && (
                <div className="space-y-4">
                  <button
                    type="button"
                    disabled={mediaBusy === 'banner'}
                    onClick={() => bannerInputRef.current?.click()}
                    className="w-full py-5 px-4 rounded-xl border border-dashed border-fuchsia-400/35 bg-fuchsia-500/5 hover:bg-fuchsia-500/10 text-center transition cursor-pointer disabled:opacity-50"
                  >
                    <UploadCloud className="w-6 h-6 text-fuchsia-300 mx-auto mb-1.5" />
                    <div className="text-xs font-semibold text-white">
                      Importer un fichier image depuis votre appareil
                    </div>
                    <div className="text-[11px] text-slate-400 mt-0.5">
                      PNG, JPEG, WebP ou GIF — recommandé 16:9 (12 Mo max)
                    </div>
                  </button>

                  <div className="space-y-2">
                    <label className="block text-[11px] font-medium text-slate-400">
                      Ou coller une URL directe d’image (https://...)
                    </label>
                    <div className="flex gap-2">
                      <div className="relative flex-1">
                        <Link2 className="w-3.5 h-3.5 text-slate-500 absolute left-3 top-1/2 -translate-y-1/2" />
                        <input
                          type="url"
                          value={bannerCustomUrl}
                          onChange={(e) => setBannerCustomUrl(e.target.value)}
                          placeholder="https://exemple.com/banniere-16-9.jpg"
                          className="w-full pl-8 pr-3 py-2 rounded-xl bg-slate-950/70 border border-white/10 text-white placeholder-slate-500 text-xs focus:outline-none focus:border-fuchsia-500/60"
                        />
                      </div>
                      <button
                        type="button"
                        disabled={mediaBusy === 'banner' || !bannerCustomUrl.trim()}
                        onClick={() => handleApplyBannerUrl(bannerCustomUrl)}
                        className="px-3.5 py-2 rounded-xl bg-fuchsia-600/80 hover:bg-fuchsia-500 text-white text-xs font-semibold transition cursor-pointer disabled:opacity-50 shrink-0"
                      >
                        Appliquer
                      </button>
                    </div>
                  </div>
                </div>
              )}
            </section>
          </div>

          {/* Personal Info & Gamer Identity Form */}
          <section className="glass-card rounded-2xl p-6">
            <div className="flex flex-wrap items-center justify-between gap-3 mb-5">
              <div>
                <h2 className="text-lg font-bold text-white flex items-center gap-2">
                  <UserIcon className="w-5 h-5 text-violet-400" />
                  Identité Gamer & Informations personnelles
                </h2>
                <p className="text-xs text-slate-400 mt-0.5">
                  Personnalisez votre carte de profil, votre console favorite et vos informations personnelles.
                </p>
              </div>
              <span className="inline-flex items-center gap-1 px-2.5 py-1 rounded-full text-[11px] font-medium bg-emerald-500/10 text-emerald-300 border border-emerald-500/25">
                <Lock className="w-3 h-3" />
                E-mail chiffré AES-256-GCM
              </span>
            </div>

            <form onSubmit={handleSaveProfile} className="space-y-5">
              <div className="grid grid-cols-1 md:grid-cols-2 gap-4">
                <div>
                  <label className="block text-xs font-medium uppercase tracking-wider text-slate-400 mb-1.5">
                    Nom d’affichage
                  </label>
                  <div className="relative">
                    <UserIcon className="w-4 h-4 text-slate-500 absolute left-3.5 top-1/2 -translate-y-1/2" />
                    <input
                      type="text"
                      maxLength={80}
                      value={displayName}
                      onChange={(e) => setDisplayName(e.target.value)}
                      placeholder={profile.username}
                      className="w-full pl-10 pr-4 py-2.5 rounded-xl bg-slate-950/70 border border-white/10 text-white placeholder-slate-500 focus:outline-none focus:border-violet-500/60 focus:ring-2 focus:ring-violet-500/20 transition text-sm"
                    />
                  </div>
                </div>

                <div>
                  <label className="block text-xs font-medium uppercase tracking-wider text-slate-400 mb-1.5">
                    Adresse e-mail (chiffrée au repos)
                  </label>
                  <div className="relative">
                    <Mail className="w-4 h-4 text-slate-500 absolute left-3.5 top-1/2 -translate-y-1/2" />
                    <input
                      type="email"
                      maxLength={160}
                      value={email}
                      onChange={(e) => setEmail(e.target.value)}
                      placeholder="vous@exemple.fr"
                      className="w-full pl-10 pr-4 py-2.5 rounded-xl bg-slate-950/70 border border-white/10 text-white placeholder-slate-500 focus:outline-none focus:border-violet-500/60 focus:ring-2 focus:ring-violet-500/20 transition text-sm"
                    />
                  </div>
                </div>

                <div className="md:col-span-2">
                  <label className="block text-xs font-medium uppercase tracking-wider text-slate-400 mb-1.5">
                    Console favorite
                  </label>
                  <div className="relative">
                    <Gamepad2 className="w-4 h-4 text-slate-500 absolute left-3.5 top-1/2 -translate-y-1/2 pointer-events-none" />
                    <select
                      value={favoriteConsole}
                      onChange={(e) => setFavoriteConsole(e.target.value)}
                      className="w-full pl-10 pr-4 py-2.5 rounded-xl bg-slate-950/70 border border-white/10 text-white focus:outline-none focus:border-violet-500/60 focus:ring-2 focus:ring-violet-500/20 transition text-sm"
                    >
                      <option value="">Aucune console sélectionnée</option>
                      {consoles.map((c) => (
                        <option key={c.id} value={c.id}>
                          {c.name} ({c.manufacturer})
                        </option>
                      ))}
                    </select>
                  </div>
                </div>
              </div>

              <div>
                <div className="flex items-center justify-between mb-1.5">
                  <label className="block text-xs font-medium uppercase tracking-wider text-slate-400">
                    Bio / Citation Gamer
                  </label>
                  <span className="text-[11px] text-slate-500">{bio.length} / 280</span>
                </div>
                <textarea
                  rows={2}
                  maxLength={280}
                  value={bio}
                  onChange={(e) => setBio(e.target.value)}
                  placeholder="Ex : Chasseur de 100% sur SNES et PlayStation 1 • Chrono Trigger forever !"
                  className="w-full px-3.5 py-2.5 rounded-xl bg-slate-950/70 border border-white/10 text-white placeholder-slate-500 focus:outline-none focus:border-violet-500/60 focus:ring-2 focus:ring-violet-500/20 transition text-sm resize-none"
                />
              </div>

              {/* Accent Color Swatches */}
              <div>
                <label className="block text-xs font-medium uppercase tracking-wider text-slate-400 mb-2">
                  Couleur d’accent du profil
                </label>
                <div className="flex flex-wrap items-center gap-2.5">
                  {ACCENT_COLORS.map((swatch) => {
                    const active = accentColor.toLowerCase() === swatch.hex.toLowerCase();
                    return (
                      <button
                        key={swatch.hex}
                        type="button"
                        onClick={() => setAccentColor(swatch.hex)}
                        className={`inline-flex items-center gap-2 px-3 py-1.5 rounded-xl border text-xs font-medium transition cursor-pointer ${
                          active
                            ? 'bg-white/12 border-white text-white shadow'
                            : 'bg-white/[0.03] border-white/10 text-slate-300 hover:border-white/30'
                        }`}
                      >
                        <span
                          className="w-3.5 h-3.5 rounded-full border border-white/30"
                          style={{ backgroundColor: swatch.hex }}
                        />
                        {swatch.name}
                      </button>
                    );
                  })}
                </div>
              </div>

              {/* Account permissions & save */}
              <div className="pt-2 border-t border-white/8 flex flex-col sm:flex-row sm:items-center justify-between gap-4">
                <div className="flex flex-wrap gap-2">
                  <span
                    className={`inline-flex items-center gap-1 px-2.5 py-1 rounded-lg text-xs border ${
                      profile.can_download
                        ? 'bg-emerald-500/10 text-emerald-300 border-emerald-500/25'
                        : 'bg-white/5 text-slate-500 border-white/10'
                    }`}
                  >
                    <Download className="w-3 h-3" />
                    Téléchargement
                  </span>
                  <span
                    className={`inline-flex items-center gap-1 px-2.5 py-1 rounded-lg text-xs border ${
                      profile.can_import
                        ? 'bg-cyan-500/10 text-cyan-300 border-cyan-500/25'
                        : 'bg-white/5 text-slate-500 border-white/10'
                    }`}
                  >
                    <UploadCloud className="w-3 h-3" />
                    Import ROMs
                  </span>
                  <span
                    className={`inline-flex items-center gap-1 px-2.5 py-1 rounded-lg text-xs border ${
                      profile.can_edit_metadata
                        ? 'bg-violet-500/10 text-violet-300 border-violet-500/25'
                        : 'bg-white/5 text-slate-500 border-white/10'
                    }`}
                  >
                    <Pencil className="w-3 h-3" />
                    Édition fiches
                  </span>
                  <span
                    className={`inline-flex items-center gap-1 px-2.5 py-1 rounded-lg text-xs border ${
                      profile.can_delete
                        ? 'bg-rose-500/10 text-rose-300 border-rose-500/25'
                        : 'bg-white/5 text-slate-500 border-white/10'
                    }`}
                  >
                    <Trash2 className="w-3 h-3" />
                    Suppression
                  </span>
                </div>

                <button
                  type="submit"
                  disabled={savingProfile}
                  className="px-6 py-2.5 rounded-xl text-white text-sm font-semibold shadow-lg flex items-center justify-center gap-2 transition cursor-pointer disabled:opacity-50"
                  style={{
                    background: `linear-gradient(135deg, ${accent}, #4f46e5)`,
                  }}
                >
                  <Save className="w-4 h-4" />
                  {savingProfile ? 'Enregistrement...' : 'Enregistrer le profil'}
                </button>
              </div>
            </form>
          </section>

          {/* RetroAchievements (Configuration personnelle) */}
          <section className="glass-card rounded-2xl p-6 space-y-5">
            <div className="flex flex-wrap items-start justify-between gap-3">
              <div className="flex items-center gap-3">
                <div className="w-10 h-10 rounded-xl bg-amber-500/15 border border-amber-500/30 flex items-center justify-center shrink-0">
                  <Trophy className="w-5 h-5 text-amber-400" />
                </div>
                <div>
                  <h2 className="text-lg font-bold text-white">
                    RetroAchievements (Configuration personnelle)
                  </h2>
                  <p className="text-xs text-slate-400 mt-0.5">
                    Identifiants propres à votre compte pour afficher vos succès, points Hardcore/Softcore et rang en direct.
                  </p>
                </div>
              </div>

              {profile.ra_api_key_set && (
                <span className="inline-flex items-center gap-1.5 px-3 py-1 rounded-full text-xs font-semibold bg-emerald-500/15 text-emerald-300 border border-emerald-500/30 shrink-0">
                  <CheckCircle2 className="w-3.5 h-3.5" />
                  Clé API enregistrée
                </span>
              )}
            </div>

            <div className="px-3.5 py-2.5 rounded-xl bg-amber-500/10 border border-amber-500/25 text-amber-200 text-xs flex flex-wrap items-center justify-between gap-2">
              <span>
                Récupérez votre <strong>Web API Key</strong> dans la section <em>Keys</em> de vos paramètres RetroAchievements. Votre clé est chiffrée AES-256-GCM au repos et n’est jamais renvoyée en clair.
              </span>
              <a
                href="https://retroachievements.org/settings"
                target="_blank"
                rel="noreferrer"
                className="inline-flex items-center gap-1 font-semibold text-amber-100 hover:text-white underline shrink-0"
              >
                retroachievements.org/settings
                <ExternalLink className="w-3.5 h-3.5" />
              </a>
            </div>

            {raMsg && (
              <div
                className={`px-3.5 py-2.5 rounded-xl text-xs flex items-center gap-2 border ${
                  raMsg.type === 'ok'
                    ? 'bg-emerald-500/15 border-emerald-500/30 text-emerald-200'
                    : 'bg-rose-500/15 border-rose-500/30 text-rose-200'
                }`}
              >
                {raMsg.type === 'ok' ? (
                  <CheckCircle2 className="w-4 h-4 shrink-0" />
                ) : (
                  <AlertTriangle className="w-4 h-4 shrink-0" />
                )}
                <span>{raMsg.text}</span>
              </div>
            )}

            <form onSubmit={handleSaveRaConfig} className="space-y-4">
              <div className="grid grid-cols-1 md:grid-cols-2 gap-4">
                <div>
                  <label className="block text-xs font-medium uppercase tracking-wider text-slate-400 mb-1.5">
                    Pseudo RetroAchievements
                  </label>
                  <div className="relative">
                    <Trophy className="w-4 h-4 text-amber-400/80 absolute left-3.5 top-1/2 -translate-y-1/2" />
                    <input
                      type="text"
                      maxLength={64}
                      value={raUsername}
                      onChange={(e) => setRaUsername(e.target.value)}
                      placeholder="Ex : RetroHunter94"
                      className="w-full pl-10 pr-4 py-2.5 rounded-xl bg-slate-950/70 border border-white/10 text-white placeholder-slate-500 focus:outline-none focus:border-amber-500/60 focus:ring-2 focus:ring-amber-500/20 transition text-sm"
                    />
                  </div>
                </div>

                <div>
                  <label className="block text-xs font-medium uppercase tracking-wider text-slate-400 mb-1.5">
                    Clé API Web RetroAchievements
                  </label>
                  <div className="relative">
                    <KeyRound className="w-4 h-4 text-amber-400/80 absolute left-3.5 top-1/2 -translate-y-1/2" />
                    <input
                      type={showRaApiKey ? 'text' : 'password'}
                      maxLength={256}
                      value={raApiKeyInput}
                      onChange={(e) => setRaApiKeyInput(e.target.value)}
                      placeholder={
                        profile.ra_api_key_set
                          ? '•••••••• (enregistrée — laisser vide pour conserver)'
                          : 'Collez votre Web API Key'
                      }
                      autoComplete="off"
                      className="w-full pl-10 pr-11 py-2.5 rounded-xl bg-slate-950/70 border border-white/10 text-white placeholder-slate-500 focus:outline-none focus:border-amber-500/60 focus:ring-2 focus:ring-amber-500/20 transition text-sm font-mono"
                    />
                    <button
                      type="button"
                      onClick={() => setShowRaApiKey((v) => !v)}
                      className="absolute right-2.5 top-1/2 -translate-y-1/2 p-1.5 rounded-lg text-slate-400 hover:text-white hover:bg-white/10 transition cursor-pointer"
                      title={showRaApiKey ? 'Masquer la clé' : 'Afficher la clé'}
                    >
                      {showRaApiKey ? <EyeOff className="w-4 h-4" /> : <Eye className="w-4 h-4" />}
                    </button>
                  </div>
                </div>
              </div>

              <div className="pt-2 border-t border-white/8 flex flex-wrap items-center justify-between gap-3">
                <div>
                  {profile.ra_api_key_set && (
                    <button
                      type="button"
                      onClick={handleClearRaApiKey}
                      disabled={savingRa}
                      className="px-4 py-2 rounded-xl bg-rose-500/10 hover:bg-rose-500/20 border border-rose-500/30 text-rose-300 text-xs font-semibold flex items-center gap-1.5 transition cursor-pointer disabled:opacity-50"
                    >
                      <Trash2 className="w-3.5 h-3.5" />
                      Supprimer la clé
                    </button>
                  )}
                </div>

                <button
                  type="submit"
                  disabled={savingRa}
                  className="px-5 py-2.5 rounded-xl bg-gradient-to-r from-amber-500 to-orange-600 hover:from-amber-400 hover:to-orange-500 text-slate-950 font-bold text-sm shadow-lg shadow-amber-500/20 flex items-center justify-center gap-2 transition cursor-pointer disabled:opacity-50"
                >
                  {savingRa ? (
                    <Loader2 className="w-4 h-4 animate-spin" />
                  ) : (
                    <Save className="w-4 h-4" />
                  )}
                  {savingRa ? 'Synchronisation...' : 'Enregistrer RetroAchievements'}
                </button>
              </div>
            </form>
          </section>

          {/* SURPRISE: Badges & Succès RomVault */}
          <section className="glass-card rounded-2xl p-6 space-y-4">
            <div className="flex flex-col sm:flex-row sm:items-center justify-between gap-3">
              <div>
                <h2 className="text-lg font-bold text-white flex items-center gap-2">
                  <Award className="w-5 h-5 text-amber-400" />
                  Badges & Succès RomVault
                </h2>
                <p className="text-xs text-slate-400 mt-0.5">
                  Débloquez des badges Bronze, Argent, Or et Platine grâce à votre activité, votre sécurité et RetroAchievements.
                </p>
              </div>
              <button
                type="button"
                onClick={handleExportGamerCard}
                disabled={exportingCard}
                className="px-4 py-2 rounded-xl bg-amber-500/15 hover:bg-amber-500/25 border border-amber-400/35 text-amber-200 text-xs font-semibold inline-flex items-center gap-2 transition cursor-pointer self-start sm:self-auto"
              >
                <Download className="w-3.5 h-3.5" />
                {exportingCard ? 'Exportation...' : 'Exporter ma Gamer Card (PNG)'}
              </button>
            </div>

            <div className="grid grid-cols-1 sm:grid-cols-2 lg:grid-cols-3 xl:grid-cols-4 gap-3.5">
              {profile.stats.badges.map((badge: UserProfileBadge) => {
                const st = getTierStyle(badge.tier, badge.unlocked);
                const pct = Math.min(
                  100,
                  Math.round((badge.progress_current / Math.max(1, badge.progress_target)) * 100)
                );
                return (
                  <div
                    key={badge.id}
                    className={`rounded-2xl p-4 border transition flex flex-col justify-between gap-3 ${st.border} ${
                      badge.unlocked ? '' : 'opacity-70'
                    }`}
                  >
                    <div className="flex items-start justify-between gap-2">
                      <div
                        className={`w-10 h-10 rounded-xl bg-slate-950/70 border border-white/10 flex items-center justify-center shrink-0 ${st.iconColor}`}
                      >
                        {renderBadgeIcon(badge.icon, 'w-5 h-5')}
                      </div>
                      <span
                        className={`px-2 py-0.5 rounded-full text-[10px] font-bold uppercase tracking-wider border ${st.badgeBg}`}
                      >
                        {st.label}
                      </span>
                    </div>

                    <div>
                      <div className="text-sm font-bold text-white">{badge.title}</div>
                      <p className="text-xs text-slate-400 mt-0.5 leading-snug">
                        {badge.description}
                      </p>
                    </div>

                    <div className="space-y-1">
                      <div className="flex items-center justify-between text-[10px] font-mono text-slate-400">
                        <span>Progression</span>
                        <span>
                          {formatNumber(badge.progress_current)} / {formatNumber(badge.progress_target)}
                        </span>
                      </div>
                      <div className="w-full h-1.5 rounded-full bg-white/10 overflow-hidden">
                        <div
                          className="h-full rounded-full transition-all"
                          style={{
                            width: `${pct}%`,
                            backgroundColor: badge.unlocked ? accent : '#64748b',
                          }}
                        />
                      </div>
                    </div>
                  </div>
                );
              })}
            </div>
          </section>
        </div>
      )}

      {/* ===================================================================== */}
      {/* TAB 2: SÉCURITÉ & ACCÈS (100% PRESERVED + SSO AUTHENTIK)              */}
      {/* ===================================================================== */}
      {activeTab === 'security' && (
        <div className="space-y-6">
          {/* Authentik / OIDC Single Sign-On Account Link Card */}
          {(oidc?.enabled || profile.oidc_linked) && (
            <section className="glass-card rounded-2xl p-6 border border-orange-500/25">
              <div className="flex flex-col sm:flex-row sm:items-center justify-between gap-3 mb-4">
                <div>
                  <h2 className="text-lg font-bold text-white flex items-center gap-2">
                    <ShieldCheck className="w-5 h-5 text-orange-400" />
                    Connexion unique SSO ({profile.oidc_provider || oidc?.provider_name || 'Authentik'})
                  </h2>
                  <p className="text-xs text-slate-400 mt-0.5">
                    Associez votre identité OpenID Connect pour vous connecter en 1 clic et bénéficier du Single Logout.
                  </p>
                </div>

                {profile.oidc_linked ? (
                  <span className="inline-flex items-center gap-1.5 px-3 py-1 rounded-full text-xs font-semibold bg-emerald-500/15 text-emerald-300 border border-emerald-500/30 self-start sm:self-auto">
                    <CheckCircle2 className="w-3.5 h-3.5" />
                    Associé à {profile.oidc_provider || 'Authentik'}
                  </span>
                ) : (
                  <span className="inline-flex items-center gap-1.5 px-3 py-1 rounded-full text-xs font-semibold bg-slate-800 text-slate-400 border border-white/10 self-start sm:self-auto">
                    Non associé
                  </span>
                )}
              </div>

              {oidcMsg && (
                <div
                  className={`mb-4 px-3.5 py-2.5 rounded-xl text-sm border ${
                    oidcMsg.type === 'ok'
                      ? 'bg-emerald-500/10 border-emerald-500/30 text-emerald-300'
                      : 'bg-rose-500/10 border-rose-500/30 text-rose-300'
                  }`}
                >
                  {oidcMsg.text}
                </div>
              )}

              {profile.oidc_linked ? (
                <div className="flex flex-col sm:flex-row sm:items-center justify-between gap-4 p-4 rounded-xl bg-slate-950/60 border border-white/8">
                  <div className="min-w-0 space-y-1">
                    <div className="text-xs text-slate-400">Identifiant externe OIDC (Subject)</div>
                    <code className="block text-xs font-mono text-orange-200 truncate">
                      {profile.oidc_sub || 'Lié'}
                    </code>
                    {profile.has_local_password === false && (
                      <p className="text-[11px] text-amber-300/90 pt-1">
                        Astuce : définissez un mot de passe local ci-dessous (ou une Passkey) si vous souhaitez pouvoir dissocier le SSO.
                      </p>
                    )}
                  </div>
                  <button
                    type="button"
                    disabled={oidcBusy}
                    onClick={handleUnlinkOidc}
                    className="px-4 py-2 rounded-xl bg-rose-500/15 hover:bg-rose-500/25 border border-rose-500/30 text-rose-300 text-xs font-semibold transition cursor-pointer shrink-0 disabled:opacity-50"
                  >
                    {oidcBusy ? 'Dissociation…' : 'Dissocier ce compte SSO'}
                  </button>
                </div>
              ) : (
                <button
                  type="button"
                  disabled={oidcBusy || !oidc?.enabled}
                  onClick={handleStartOidcLink}
                  className="px-4 py-2.5 rounded-xl bg-gradient-to-r from-[#fd4b2d] to-orange-500 hover:from-[#ff5b3f] hover:to-orange-400 disabled:opacity-50 text-white text-sm font-semibold shadow-lg shadow-orange-600/20 inline-flex items-center gap-2 transition cursor-pointer"
                >
                  <Link2 className="w-4 h-4" />
                  {oidcBusy
                    ? 'Redirection...'
                    : `Associer mon compte ${oidc?.provider_name || 'Authentik'}`}
                </button>
              )}
            </section>
          )}

          {/* Password Change */}
          <section className="glass-card rounded-2xl p-6">
            <h2 className="text-lg font-bold text-white flex items-center gap-2 mb-1">
              <Lock className="w-5 h-5 text-cyan-400" />
              {profile.has_local_password === false
                ? 'Définir un mot de passe local'
                : 'Modifier le mot de passe'}
            </h2>
            <p className="text-xs text-slate-400 mb-4">
              {profile.has_local_password === false
                ? 'Votre compte a été créé via SSO. Vous pouvez définir un mot de passe local optionnel (hachage Argon2id).'
                : 'Votre mot de passe actuel est requis pour toute modification (hachage Argon2id).'}
            </p>

            {passwordMsg && (
              <div
                className={`mb-4 px-3.5 py-2.5 rounded-xl text-sm border ${
                  passwordMsg.type === 'ok'
                    ? 'bg-emerald-500/10 border-emerald-500/30 text-emerald-300'
                    : 'bg-rose-500/10 border-rose-500/30 text-rose-300'
                }`}
              >
                {passwordMsg.text}
              </div>
            )}

            <form onSubmit={handleChangePassword} className="grid grid-cols-1 md:grid-cols-3 gap-4 items-end">
              {profile.has_local_password !== false && (
                <div>
                  <label className="block text-xs font-medium uppercase tracking-wider text-slate-400 mb-1.5">
                    Mot de passe actuel
                  </label>
                  <input
                    type="password"
                    required
                    value={currentPassword}
                    onChange={(e) => setCurrentPassword(e.target.value)}
                    placeholder="••••••••"
                    className="w-full px-3.5 py-2.5 rounded-xl bg-slate-950/70 border border-white/10 text-white placeholder-slate-500 focus:outline-none focus:border-cyan-500/60 focus:ring-2 focus:ring-cyan-500/20 transition text-sm"
                  />
                </div>
              )}

              <div>
                <label className="block text-xs font-medium uppercase tracking-wider text-slate-400 mb-1.5">
                  Nouveau mot de passe (min. 6 car.)
                </label>
                <input
                  type="password"
                  required
                  minLength={6}
                  value={newPassword}
                  onChange={(e) => setNewPassword(e.target.value)}
                  placeholder="••••••••"
                  className="w-full px-3.5 py-2.5 rounded-xl bg-slate-950/70 border border-white/10 text-white placeholder-slate-500 focus:outline-none focus:border-cyan-500/60 focus:ring-2 focus:ring-cyan-500/20 transition text-sm"
                />
              </div>

              <div>
                <label className="block text-xs font-medium uppercase tracking-wider text-slate-400 mb-1.5">
                  Confirmer le nouveau mot de passe
                </label>
                <input
                  type="password"
                  required
                  minLength={6}
                  value={confirmPassword}
                  onChange={(e) => setConfirmPassword(e.target.value)}
                  placeholder="••••••••"
                  className="w-full px-3.5 py-2.5 rounded-xl bg-slate-950/70 border border-white/10 text-white placeholder-slate-500 focus:outline-none focus:border-cyan-500/60 focus:ring-2 focus:ring-cyan-500/20 transition text-sm"
                />
              </div>

              <div className="md:col-span-3 flex justify-end">
                <button
                  type="submit"
                  disabled={savingPassword}
                  className="px-5 py-2.5 rounded-xl bg-cyan-600/80 hover:bg-cyan-500 disabled:opacity-50 text-white text-sm font-semibold shadow-lg shadow-cyan-600/20 inline-flex items-center justify-center gap-2 transition cursor-pointer"
                >
                  <KeyRound className="w-4 h-4" />
                  {savingPassword ? 'Mise à jour...' : 'Mettre à jour le mot de passe'}
                </button>
              </div>
            </form>
          </section>

          {/* TOTP 2FA */}
          <section className="glass-card rounded-2xl p-6">
            <div className="flex flex-col sm:flex-row sm:items-center justify-between gap-3 mb-4">
              <div>
                <h2 className="text-lg font-bold text-white flex items-center gap-2">
                  <Smartphone className="w-5 h-5 text-emerald-400" />
                  Double authentification (TOTP)
                </h2>
                <p className="text-xs text-slate-400 mt-0.5">
                  Compatible Google Authenticator, Authy, 1Password, Bitwarden, Proton Pass et FreeOTP.
                </p>
              </div>
              {profile.totp_enabled ? (
                <span className="inline-flex items-center gap-1.5 px-3 py-1 rounded-full text-xs font-semibold bg-emerald-500/15 text-emerald-300 border border-emerald-500/30 self-start sm:self-auto">
                  <CheckCircle2 className="w-3.5 h-3.5" />
                  Activée ({profile.recovery_codes_remaining} codes de secours restants)
                </span>
              ) : (
                <span className="inline-flex items-center gap-1.5 px-3 py-1 rounded-full text-xs font-semibold bg-slate-800 text-slate-400 border border-white/10 self-start sm:self-auto">
                  Non activée
                </span>
              )}
            </div>

            {totpMsg && (
              <div
                className={`mb-4 px-3.5 py-2.5 rounded-xl text-sm border ${
                  totpMsg.type === 'ok'
                    ? 'bg-emerald-500/10 border-emerald-500/30 text-emerald-300'
                    : 'bg-rose-500/10 border-rose-500/30 text-rose-300'
                }`}
              >
                {totpMsg.text}
              </div>
            )}

            {recoveryCodes && recoveryCodes.length > 0 && (
              <div className="mb-5 p-4 rounded-xl bg-amber-500/10 border border-amber-500/30 space-y-3">
                <div className="flex flex-col sm:flex-row sm:items-center justify-between gap-2">
                  <div className="flex items-center gap-2 text-amber-300 font-semibold text-sm">
                    <AlertTriangle className="w-4 h-4 shrink-0" />
                    Enregistrez vos 8 codes de secours (affichés une seule fois)
                  </div>
                  <button
                    type="button"
                    onClick={handleCopyRecoveryCodes}
                    className="inline-flex items-center gap-1.5 px-3 py-1.5 rounded-lg bg-amber-500/20 hover:bg-amber-500/30 text-amber-200 text-xs font-medium transition cursor-pointer"
                  >
                    {copiedCodes ? <Check className="w-3.5 h-3.5" /> : <Copy className="w-3.5 h-3.5" />}
                    {copiedCodes ? 'Copiés !' : 'Copier tous les codes'}
                  </button>
                </div>
                <div className="grid grid-cols-2 sm:grid-cols-4 gap-2">
                  {recoveryCodes.map((code) => (
                    <div
                      key={code}
                      className="px-3 py-2 rounded-lg bg-slate-950/80 border border-amber-500/20 text-center font-mono text-sm text-amber-100 tracking-wider"
                    >
                      {code}
                    </div>
                  ))}
                </div>
              </div>
            )}

            {!profile.totp_enabled && !totpSetupData && (
              <button
                type="button"
                disabled={totpBusy}
                onClick={handleStartTotpSetup}
                className="px-4 py-2.5 rounded-xl bg-emerald-600/80 hover:bg-emerald-500 disabled:opacity-50 text-white text-sm font-semibold shadow-lg shadow-emerald-600/20 inline-flex items-center gap-2 transition cursor-pointer"
              >
                <ShieldCheck className="w-4 h-4" />
                {totpBusy ? 'Génération...' : 'Configurer la double authentification (2FA)'}
              </button>
            )}

            {!profile.totp_enabled && totpSetupData && (
              <div className="grid grid-cols-1 md:grid-cols-[240px_1fr] gap-6 items-start p-4 rounded-xl bg-slate-950/60 border border-white/10">
                <div className="flex flex-col items-center">
                  <div
                    className="p-3 rounded-xl bg-white shadow-lg"
                    dangerouslySetInnerHTML={{ __html: totpSetupData.qr_svg }}
                  />
                  <span className="text-[11px] text-slate-400 mt-2 text-center">
                    Scannez ce QR code avec votre application d’authentification
                  </span>
                </div>

                <div className="space-y-4">
                  <div>
                    <div className="text-xs font-medium uppercase tracking-wider text-slate-400 mb-1.5">
                      Clé manuelle (Base32)
                    </div>
                    <div className="flex items-center gap-2">
                      <code className="flex-1 px-3 py-2 rounded-xl bg-slate-900 border border-white/10 text-cyan-300 font-mono text-xs break-all">
                        {totpSetupData.secret}
                      </code>
                      <button
                        type="button"
                        onClick={handleCopySecret}
                        className="px-3 py-2 rounded-xl bg-white/5 hover:bg-white/10 border border-white/10 text-slate-200 text-xs inline-flex items-center gap-1.5 transition cursor-pointer"
                      >
                        {copiedSecret ? (
                          <Check className="w-3.5 h-3.5 text-emerald-400" />
                        ) : (
                          <Copy className="w-3.5 h-3.5" />
                        )}
                        {copiedSecret ? 'Copié' : 'Copier'}
                      </button>
                    </div>
                  </div>

                  <form onSubmit={handleVerifyTotp} className="space-y-3">
                    <div>
                      <label className="block text-xs font-medium uppercase tracking-wider text-slate-400 mb-1.5">
                        Code de vérification à 6 chiffres
                      </label>
                      <input
                        type="text"
                        inputMode="numeric"
                        required
                        maxLength={8}
                        value={totpVerifyCode}
                        onChange={(e) => setTotpVerifyCode(e.target.value)}
                        placeholder="123456"
                        className="w-full max-w-xs px-3.5 py-2.5 rounded-xl bg-slate-900 border border-white/10 text-white font-mono text-lg tracking-widest placeholder-slate-600 focus:outline-none focus:border-emerald-500/60 focus:ring-2 focus:ring-emerald-500/20 transition"
                      />
                    </div>
                    <div className="flex flex-wrap gap-2">
                      <button
                        type="submit"
                        disabled={totpBusy}
                        className="px-4 py-2 rounded-xl bg-emerald-600 hover:bg-emerald-500 disabled:opacity-50 text-white text-sm font-semibold transition cursor-pointer"
                      >
                        {totpBusy ? 'Vérification...' : 'Valider et activer la 2FA'}
                      </button>
                      <button
                        type="button"
                        onClick={() => setTotpSetupData(null)}
                        className="px-4 py-2 rounded-xl bg-white/5 hover:bg-white/10 text-slate-300 text-sm transition cursor-pointer"
                      >
                        Annuler
                      </button>
                    </div>
                  </form>
                </div>
              </div>
            )}

            {profile.totp_enabled && (
              <div>
                {!showDisableTotp ? (
                  <button
                    type="button"
                    onClick={() => setShowDisableTotp(true)}
                    className="px-4 py-2 rounded-xl bg-rose-500/15 hover:bg-rose-500/25 border border-rose-500/30 text-rose-300 text-sm font-medium transition cursor-pointer"
                  >
                    Désactiver la double authentification
                  </button>
                ) : (
                  <form
                    onSubmit={handleDisableTotp}
                    className="p-4 rounded-xl bg-rose-500/5 border border-rose-500/25 space-y-3 max-w-md"
                  >
                    <div className="text-sm font-semibold text-rose-300">
                      Confirmation de désactivation 2FA
                    </div>
                    <input
                      type="password"
                      required
                      value={disablePassword}
                      onChange={(e) => setDisablePassword(e.target.value)}
                      placeholder="Mot de passe actuel"
                      className="w-full px-3.5 py-2 rounded-xl bg-slate-950/70 border border-white/10 text-white text-sm placeholder-slate-500 focus:outline-none focus:border-rose-500/60"
                    />
                    <input
                      type="text"
                      required
                      value={disableCode}
                      onChange={(e) => setDisableCode(e.target.value)}
                      placeholder="Code TOTP (6 chiffres) ou code de secours"
                      className="w-full px-3.5 py-2 rounded-xl bg-slate-950/70 border border-white/10 text-white font-mono text-sm placeholder-slate-500 focus:outline-none focus:border-rose-500/60"
                    />
                    <div className="flex gap-2">
                      <button
                        type="submit"
                        disabled={totpBusy}
                        className="px-4 py-2 rounded-xl bg-rose-600 hover:bg-rose-500 disabled:opacity-50 text-white text-sm font-semibold transition cursor-pointer"
                      >
                        {totpBusy ? 'Désactivation...' : 'Confirmer'}
                      </button>
                      <button
                        type="button"
                        onClick={() => {
                          setShowDisableTotp(false);
                          setDisablePassword('');
                          setDisableCode('');
                        }}
                        className="px-4 py-2 rounded-xl bg-white/5 hover:bg-white/10 text-slate-300 text-sm transition cursor-pointer"
                      >
                        Annuler
                      </button>
                    </div>
                  </form>
                )}
              </div>
            )}
          </section>

          {/* WebAuthn / Passkeys */}
          <section className="glass-card rounded-2xl p-6">
            <div className="flex flex-col sm:flex-row sm:items-center justify-between gap-2 mb-4">
              <div>
                <h2 className="text-lg font-bold text-white flex items-center gap-2">
                  <Fingerprint className="w-5 h-5 text-violet-400" />
                  Clés d’authentification (Passkeys / FIDO2)
                </h2>
                <p className="text-xs text-slate-400 mt-0.5">
                  Connectez-vous sans mot de passe avec Touch ID, Face ID, Windows Hello, YubiKey ou votre gestionnaire de mots de passe.
                </p>
              </div>
            </div>

            {!webAuthnAvailable && (
              <div className="mb-4 p-4 rounded-xl bg-amber-500/10 border border-amber-500/30 text-amber-200 text-sm flex items-start gap-3">
                <AlertTriangle className="w-5 h-5 text-amber-400 shrink-0 mt-0.5" />
                <div>
                  <div className="font-semibold">Contexte sécurisé requis pour WebAuthn</div>
                  <p className="text-xs text-amber-200/80 mt-0.5">
                    Les navigateurs exigent une connexion <strong>HTTPS</strong> (ou{' '}
                    <code>localhost</code>) pour enregistrer ou utiliser une clé d’authentification
                    (Passkey). Ouvrez RomVault via votre domaine HTTPS pour activer cette
                    fonctionnalité.
                  </p>
                </div>
              </div>
            )}

            {passkeyMsg && (
              <div
                className={`mb-4 px-3.5 py-2.5 rounded-xl text-sm border ${
                  passkeyMsg.type === 'ok'
                    ? 'bg-emerald-500/10 border-emerald-500/30 text-emerald-300'
                    : 'bg-rose-500/10 border-rose-500/30 text-rose-300'
                }`}
              >
                {passkeyMsg.text}
              </div>
            )}

            <form onSubmit={handleAddPasskey} className="flex flex-col sm:flex-row gap-3 mb-5">
              <input
                type="text"
                maxLength={64}
                value={newKeyLabel}
                onChange={(e) => setNewKeyLabel(e.target.value)}
                placeholder="Nom de la clé (ex : MacBook Touch ID, YubiKey 5, iPhone)"
                disabled={!webAuthnAvailable || addingPasskey}
                className="flex-1 px-3.5 py-2.5 rounded-xl bg-slate-950/70 border border-white/10 text-white placeholder-slate-500 focus:outline-none focus:border-violet-500/60 focus:ring-2 focus:ring-violet-500/20 transition text-sm disabled:opacity-50"
              />
              <button
                type="submit"
                disabled={!webAuthnAvailable || addingPasskey}
                className="px-4 py-2.5 rounded-xl bg-gradient-to-r from-violet-600 to-cyan-600 hover:from-violet-500 hover:to-cyan-500 disabled:opacity-50 text-white text-sm font-semibold shadow-lg shadow-violet-600/20 inline-flex items-center justify-center gap-2 transition cursor-pointer whitespace-nowrap"
              >
                <Plus className="w-4 h-4" />
                {addingPasskey ? 'En attente de la clé...' : 'Ajouter une clé'}
              </button>
            </form>

            {passkeys.length === 0 ? (
              <div className="p-5 rounded-xl bg-slate-950/40 border border-white/5 text-center text-sm text-slate-400">
                Aucune clé d’authentification enregistrée pour le moment.
              </div>
            ) : (
              <div className="space-y-2.5">
                {passkeys.map((key) => (
                  <div
                    key={key.id}
                    className="flex items-center justify-between gap-3 p-3.5 rounded-xl bg-white/[0.03] border border-white/8 hover:border-violet-500/30 transition"
                  >
                    <div className="flex items-center gap-3 min-w-0">
                      <div className="w-10 h-10 rounded-xl bg-violet-500/15 border border-violet-500/25 flex items-center justify-center text-violet-300 shrink-0">
                        <KeyRound className="w-5 h-5" />
                      </div>
                      <div className="min-w-0">
                        <div className="text-sm font-semibold text-white truncate">{key.label}</div>
                        <div className="text-xs text-slate-400 flex flex-wrap gap-x-3 gap-y-0.5 mt-0.5">
                          <span>Ajoutée le {formatDateTime(key.created_at)}</span>
                          <span>•</span>
                          <span>Dernière utilisation : {formatDateTime(key.last_used_at)}</span>
                        </div>
                      </div>
                    </div>
                    <button
                      type="button"
                      onClick={() => handleDeletePasskey(key)}
                      className="p-2 rounded-lg bg-rose-500/10 hover:bg-rose-500/20 text-rose-300 border border-rose-500/20 transition cursor-pointer shrink-0"
                      title="Révoquer cette clé"
                    >
                      <Trash2 className="w-4 h-4" />
                    </button>
                  </div>
                ))}
              </div>
            )}
          </section>
        </div>
      )}

      {/* ===================================================================== */}
      {/* TAB 3: ACTIVITÉ & STATISTIQUES                                        */}
      {/* ===================================================================== */}
      {activeTab === 'activity' && (
        <div className="space-y-6">
          {/* Personal KPIs */}
          <div className="grid grid-cols-2 lg:grid-cols-4 gap-4">
            <div className="glass-card rounded-2xl p-5 border border-white/8">
              <div className="flex items-center justify-between text-emerald-400 mb-2">
                <span className="text-xs font-semibold uppercase tracking-wider text-slate-400">
                  Téléchargements
                </span>
                <Download className="w-4 h-4" />
              </div>
              <div className="text-2xl font-extrabold text-white">
                {formatNumber(profile.stats.downloads_count)}
              </div>
              <div className="text-[11px] text-slate-500 mt-0.5">ROMs, extras & BIOS</div>
            </div>

            <div className="glass-card rounded-2xl p-5 border border-white/8">
              <div className="flex items-center justify-between text-cyan-400 mb-2">
                <span className="text-xs font-semibold uppercase tracking-wider text-slate-400">
                  Imports ROMs
                </span>
                <UploadCloud className="w-4 h-4" />
              </div>
              <div className="text-2xl font-extrabold text-white">
                {formatNumber(profile.stats.imports_count)}
              </div>
              <div className="text-[11px] text-slate-500 mt-0.5">Ajoutés au Vault</div>
            </div>

            <div className="glass-card rounded-2xl p-5 border border-white/8">
              <div className="flex items-center justify-between text-violet-400 mb-2">
                <span className="text-xs font-semibold uppercase tracking-wider text-slate-400">
                  Éditions & Scraping
                </span>
                <Sparkles className="w-4 h-4" />
              </div>
              <div className="text-2xl font-extrabold text-white">
                {formatNumber(profile.stats.edits_count)}
              </div>
              <div className="text-[11px] text-slate-500 mt-0.5">Fiches enrichies</div>
            </div>

            <div className="glass-card rounded-2xl p-5 border border-white/8">
              <div className="flex items-center justify-between text-amber-400 mb-2">
                <span className="text-xs font-semibold uppercase tracking-wider text-slate-400">
                  Uploads BIOS
                </span>
                <Cpu className="w-4 h-4" />
              </div>
              <div className="text-2xl font-extrabold text-white">
                {formatNumber(profile.stats.bios_uploads_count)}
              </div>
              <div className="text-[11px] text-slate-500 mt-0.5">
                {formatNumber(profile.stats.total_actions)} actions au total
              </div>
            </div>
          </div>

          {/* Recent Activity */}
          <section className="glass-card rounded-2xl p-6">
            <div className="flex flex-wrap items-center justify-between gap-2 mb-4">
              <h2 className="text-lg font-bold text-white flex items-center gap-2">
                <Activity className="w-5 h-5 text-cyan-400" />
                Journal d’activité récente
              </h2>
              <span className="text-xs text-slate-400 flex items-center gap-1.5">
                <Clock className="w-3.5 h-3.5 text-slate-500" />
                Dernière connexion : {formatDateTime(profile.last_login_at)}
              </span>
            </div>

            {profile.recent_activity.length === 0 ? (
              <div className="text-sm text-slate-400 py-6 text-center">
                Aucun événement enregistré récemment.
              </div>
            ) : (
              <div className="divide-y divide-white/5">
                {profile.recent_activity.map((ev) => {
                  const badge = formatActionLabel(ev.action);
                  return (
                    <div
                      key={ev.id}
                      className="py-3 flex flex-col sm:flex-row sm:items-center justify-between gap-2"
                    >
                      <div className="flex flex-wrap items-center gap-2.5 min-w-0">
                        <span
                          className={`px-2.5 py-0.5 rounded-full text-[11px] font-semibold border whitespace-nowrap ${badge.color}`}
                        >
                          {badge.label}
                        </span>
                        <span className="text-sm text-slate-200 truncate">
                          {ev.details || ev.target_name || ev.action}
                        </span>
                      </div>
                      <span className="text-xs text-slate-500 whitespace-nowrap">
                        {formatDateTime(ev.created_at)}
                      </span>
                    </div>
                  );
                })}
              </div>
            )}
          </section>
        </div>
      )}
    </div>
  );
};
