import React, { useCallback, useEffect, useState } from 'react';
import {
  Activity,
  AlertTriangle,
  Check,
  CheckCircle2,
  Clock,
  Copy,
  Download,
  Fingerprint,
  KeyRound,
  Lock,
  Mail,
  Pencil,
  Plus,
  Save,
  Shield,
  ShieldAlert,
  ShieldCheck,
  Smartphone,
  Trash2,
  UploadCloud,
  User as UserIcon,
} from 'lucide-react';
import { api } from '../api';
import type { PasskeyInfo, TotpSetupResponse, UserProfile } from '../types';
import { createPasskeyCredential, isWebAuthnSupported } from '../webauthn';

interface Props {
  onProfileChanged?: (profile: UserProfile) => void;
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
    default:
      return {
        label: action,
        color: 'bg-white/10 text-slate-300 border-white/15',
      };
  }
}

export const ProfileView: React.FC<Props> = ({ onProfileChanged }) => {
  const [profile, setProfile] = useState<UserProfile | null>(null);
  const [passkeys, setPasskeys] = useState<PasskeyInfo[]>([]);
  const [loading, setLoading] = useState(true);
  const [globalError, setGlobalError] = useState<string | null>(null);

  // Personal info state
  const [displayName, setDisplayName] = useState('');
  const [email, setEmail] = useState('');
  const [savingProfile, setSavingProfile] = useState(false);
  const [profileMsg, setProfileMsg] = useState<{ type: 'ok' | 'err'; text: string } | null>(null);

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

  const loadAll = useCallback(async () => {
    setGlobalError(null);
    try {
      const [p, keys] = await Promise.all([api.getProfile(), api.listPasskeys()]);
      setProfile(p);
      setPasskeys(keys);
      setDisplayName(p.display_name || '');
      setEmail(p.email || '');
      onProfileChanged?.(p);
    } catch (err) {
      setGlobalError(err instanceof Error ? err.message : 'Erreur de chargement du profil');
    } finally {
      setLoading(false);
    }
  }, [onProfileChanged]);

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
      });
      setProfile(updated);
      onProfileChanged?.(updated);
      setProfileMsg({ type: 'ok', text: 'Informations personnelles enregistrées et chiffrées.' });
    } catch (err) {
      setProfileMsg({
        type: 'err',
        text: err instanceof Error ? err.message : 'Erreur lors de la sauvegarde',
      });
    } finally {
      setSavingProfile(false);
    }
  };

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
        text: "WebAuthn nécessite une connexion HTTPS ou localhost.",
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

  return (
    <div className="space-y-6 max-w-5xl mx-auto">
      {/* Header */}
      <div className="glass-card rounded-2xl p-6 flex flex-col md:flex-row md:items-center justify-between gap-5">
        <div className="flex items-center gap-4">
          <div className="w-16 h-16 rounded-2xl bg-gradient-to-br from-violet-500 via-indigo-500 to-cyan-500 p-[1px] shadow-lg shadow-violet-500/20 shrink-0">
            <div className="w-full h-full rounded-2xl bg-[#0b0f1c] flex items-center justify-center text-2xl font-bold text-violet-300 uppercase">
              {(profile.display_name || profile.username)[0]}
            </div>
          </div>
          <div>
            <div className="flex flex-wrap items-center gap-2.5">
              <h1 className="text-2xl font-bold text-white">
                {profile.display_name || profile.username}
              </h1>
              <span
                className={`inline-flex items-center gap-1 px-2.5 py-0.5 rounded-full text-xs font-semibold border ${
                  isAdmin
                    ? 'bg-violet-500/15 text-violet-300 border-violet-500/30'
                    : 'bg-cyan-500/15 text-cyan-300 border-cyan-500/30'
                }`}
              >
                <Shield className="w-3 h-3" />
                {isAdmin ? 'Administrateur' : 'Utilisateur'}
              </span>
            </div>
            <p className="text-sm text-slate-400 mt-0.5">
              @{profile.username} • Membre depuis le {formatDateTime(profile.created_at)}
            </p>
          </div>
        </div>

        <div className="flex flex-wrap gap-2">
          <div
            className={`inline-flex items-center gap-1.5 px-3 py-1.5 rounded-xl text-xs font-medium border ${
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
            2FA TOTP : {profile.totp_enabled ? 'Activée' : 'Inactive'}
          </div>
          <div className="inline-flex items-center gap-1.5 px-3 py-1.5 rounded-xl text-xs font-medium border bg-cyan-500/10 text-cyan-300 border-cyan-500/30">
            <Fingerprint className="w-3.5 h-3.5" />
            {passkeys.length} {passkeys.length > 1 ? 'Passkeys' : 'Passkey'}
          </div>
        </div>
      </div>

      {/* Row 1: Personal info & Password */}
      <div className="grid grid-cols-1 lg:grid-cols-2 gap-6">
        {/* Personal Info */}
        <section className="glass-card rounded-2xl p-6 flex flex-col justify-between">
          <div>
            <div className="flex items-center justify-between gap-2 mb-4">
              <h2 className="text-lg font-bold text-white flex items-center gap-2">
                <UserIcon className="w-5 h-5 text-violet-400" />
                Informations personnelles
              </h2>
              <span className="inline-flex items-center gap-1 px-2.5 py-0.5 rounded-full text-[11px] font-medium bg-emerald-500/10 text-emerald-300 border border-emerald-500/25">
                <Lock className="w-3 h-3" />
                Chiffré AES-256-GCM
              </span>
            </div>

            {profileMsg && (
              <div
                className={`mb-4 px-3.5 py-2.5 rounded-xl text-sm border ${
                  profileMsg.type === 'ok'
                    ? 'bg-emerald-500/10 border-emerald-500/30 text-emerald-300'
                    : 'bg-rose-500/10 border-rose-500/30 text-rose-300'
                }`}
              >
                {profileMsg.text}
              </div>
            )}

            <form onSubmit={handleSaveProfile} className="space-y-4">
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
                  Adresse e-mail (stockée chiffrée au repos)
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

              <div className="pt-2">
                <div className="text-xs font-medium uppercase tracking-wider text-slate-400 mb-2">
                  Permissions du compte
                </div>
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
              </div>

              <div className="text-xs text-slate-400 flex items-center gap-1.5 pt-1">
                <Clock className="w-3.5 h-3.5 text-slate-500" />
                Dernière connexion : {formatDateTime(profile.last_login_at)}
              </div>

              <button
                type="submit"
                disabled={savingProfile}
                className="w-full py-2.5 px-4 rounded-xl bg-gradient-to-r from-violet-600 to-indigo-600 hover:from-violet-500 hover:to-indigo-500 disabled:opacity-50 text-white text-sm font-semibold shadow-lg shadow-violet-600/20 flex items-center justify-center gap-2 transition cursor-pointer"
              >
                <Save className="w-4 h-4" />
                {savingProfile ? 'Enregistrement...' : 'Enregistrer le profil'}
              </button>
            </form>
          </div>
        </section>

        {/* Password Change */}
        <section className="glass-card rounded-2xl p-6">
          <h2 className="text-lg font-bold text-white flex items-center gap-2 mb-1">
            <Lock className="w-5 h-5 text-cyan-400" />
            Modifier le mot de passe
          </h2>
          <p className="text-xs text-slate-400 mb-4">
            Votre mot de passe actuel est requis pour toute modification (hachage Argon2id).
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

          <form onSubmit={handleChangePassword} className="space-y-4">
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

            <div>
              <label className="block text-xs font-medium uppercase tracking-wider text-slate-400 mb-1.5">
                Nouveau mot de passe (min. 6 caractères)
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

            <button
              type="submit"
              disabled={savingPassword}
              className="w-full py-2.5 px-4 rounded-xl bg-cyan-600/80 hover:bg-cyan-500 disabled:opacity-50 text-white text-sm font-semibold shadow-lg shadow-cyan-600/20 flex items-center justify-center gap-2 transition cursor-pointer"
            >
              <KeyRound className="w-4 h-4" />
              {savingPassword ? 'Mise à jour...' : 'Mettre à jour le mot de passe'}
            </button>
          </form>
        </section>
      </div>

      {/* Row 2: TOTP 2FA */}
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

        {/* Newly generated recovery codes */}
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

      {/* Row 3: WebAuthn / Passkeys */}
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

      {/* Row 4: Recent Security Activity */}
      <section className="glass-card rounded-2xl p-6">
        <h2 className="text-lg font-bold text-white flex items-center gap-2 mb-4">
          <Activity className="w-5 h-5 text-cyan-400" />
          Activité récente de sécurité
        </h2>

        {profile.recent_activity.length === 0 ? (
          <div className="text-sm text-slate-400 py-4 text-center">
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
  );
};
