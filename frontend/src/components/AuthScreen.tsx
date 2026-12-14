import React, { useEffect, useMemo, useRef, useState } from 'react';
import {
  ArrowLeft,
  Fingerprint,
  Gamepad2,
  KeyRound,
  Lock,
  ShieldCheck,
  Smartphone,
  Sparkles,
  User as UserIcon,
  Wifi,
} from 'lucide-react';
import { api } from '../api';
import type { OidcPublicStatus, User } from '../types';
import { getPasskeyCredential, isWebAuthnSupported } from '../webauthn';

interface Props {
  needsSetup: boolean;
  oidc?: OidcPublicStatus;
  onAuthenticated: (user: User) => void;
}

export const AuthScreen: React.FC<Props> = ({ needsSetup, oidc, onAuthenticated }) => {
  const [username, setUsername] = useState('');
  const [password, setPassword] = useState('');
  const [confirm, setConfirm] = useState('');
  const [loading, setLoading] = useState(false);
  const [ssoRedirecting, setSsoRedirecting] = useState(false);
  const [passkeyLoading, setPasskeyLoading] = useState(false);
  const [error, setError] = useState<string | null>(null);

  // Step 2: TOTP Challenge
  const [totpChallengeToken, setTotpChallengeToken] = useState<string | null>(null);
  const [totpUsername, setTotpUsername] = useState<string>('');
  const [totpCode, setTotpCode] = useState('');

  // Local emergency bypass (?local=1) when disable_local_login or auto_redirect is active
  const initialUrlState = useMemo(() => {
    try {
      const params = new URLSearchParams(window.location.search);
      return {
        forceLocal: params.get('local') === '1' || params.get('local') === 'true',
        ssoError: params.get('sso_error'),
      };
    } catch {
      return { forceLocal: false, ssoError: null };
    }
  }, []);

  const [showEmergencyLocal, setShowEmergencyLocal] = useState<boolean>(initialUrlState.forceLocal);
  const autoRedirectTriggered = useRef(false);

  const webAuthnAvailable = isWebAuthnSupported();
  const oidcEnabled = Boolean(oidc?.enabled);
  const providerName = oidc?.provider_name?.trim() || 'Authentik';
  const hideLocalForm =
    !needsSetup && oidcEnabled && Boolean(oidc?.disable_local_login) && !showEmergencyLocal;

  // Read any SSO error from URL query and clean the address bar
  useEffect(() => {
    if (initialUrlState.ssoError) {
      setError(initialUrlState.ssoError);
      try {
        const url = new URL(window.location.href);
        url.searchParams.delete('sso_error');
        window.history.replaceState({}, '', url.pathname + (url.search ? url.search : ''));
      } catch {
        // ignore
      }
    }
  }, [initialUrlState.ssoError]);

  // Automatic SSO redirection when configured and not bypassed by ?local=1 or an active SSO error
  useEffect(() => {
    if (
      !needsSetup &&
      oidcEnabled &&
      oidc?.auto_redirect &&
      !initialUrlState.forceLocal &&
      !initialUrlState.ssoError &&
      !showEmergencyLocal &&
      !autoRedirectTriggered.current
    ) {
      autoRedirectTriggered.current = true;
      setSsoRedirecting(true);
      window.location.assign(api.oidcLoginUrl());
    }
  }, [
    needsSetup,
    oidcEnabled,
    oidc?.auto_redirect,
    initialUrlState.forceLocal,
    initialUrlState.ssoError,
    showEmergencyLocal,
  ]);

  const handleOidcLogin = () => {
    setError(null);
    setSsoRedirecting(true);
    window.location.assign(api.oidcLoginUrl());
  };

  const handleSubmit = async (e: React.FormEvent) => {
    e.preventDefault();
    setError(null);

    if (needsSetup && password !== confirm) {
      setError('Les mots de passe ne correspondent pas.');
      return;
    }

    setLoading(true);
    try {
      if (needsSetup) {
        const res = await api.setupAdmin(username, password);
        onAuthenticated(res.user);
      } else {
        const res = await api.login(
          username,
          password,
          showEmergencyLocal || initialUrlState.forceLocal
        );
        if (res.requires_totp && res.challenge_token) {
          setTotpChallengeToken(res.challenge_token);
          setTotpUsername(res.username || username);
          setTotpCode('');
        } else if (res.user) {
          onAuthenticated(res.user);
        }
      }
    } catch (err) {
      setError(err instanceof Error ? err.message : 'Erreur de connexion');
    } finally {
      setLoading(false);
    }
  };

  const handleTotpSubmit = async (e: React.FormEvent) => {
    e.preventDefault();
    if (!totpChallengeToken) return;
    setError(null);
    setLoading(true);
    try {
      const res = await api.loginTotp(totpChallengeToken, totpCode);
      onAuthenticated(res.user);
    } catch (err) {
      setError(err instanceof Error ? err.message : 'Code invalide');
    } finally {
      setLoading(false);
    }
  };

  const handlePasskeyLogin = async () => {
    setError(null);
    if (!webAuthnAvailable) {
      setError(
        'Les clés d’authentification (Passkeys) nécessitent une connexion HTTPS ou localhost.'
      );
      return;
    }

    setPasskeyLoading(true);
    try {
      const start = await api.passkeyLoginStart(username.trim() || undefined);
      const credential = await getPasskeyCredential(start.options);
      const res = await api.passkeyLoginFinish(start.challenge_id, credential);
      onAuthenticated(res.user);
    } catch (err) {
      setError(err instanceof Error ? err.message : 'Échec de la connexion par clé');
    } finally {
      setPasskeyLoading(false);
    }
  };

  return (
    <div className="min-h-screen flex items-center justify-center p-4 relative overflow-hidden">
      {/* Ambient glow */}
      <div className="pointer-events-none absolute -top-32 left-1/2 -translate-x-1/2 w-[640px] h-[340px] rounded-full bg-violet-600/20 blur-[120px]" />
      <div className="pointer-events-none absolute -bottom-32 right-1/4 w-[480px] h-[280px] rounded-full bg-cyan-500/15 blur-[120px]" />

      <div className="w-full max-w-md relative z-10">
        <div className="flex flex-col items-center mb-8">
          <div className="w-16 h-16 rounded-2xl bg-gradient-to-br from-violet-500 via-indigo-500 to-cyan-500 p-[1px] shadow-lg shadow-violet-500/25 mb-4">
            <div className="w-full h-full rounded-2xl bg-[#0b0f1c] flex items-center justify-center">
              <Gamepad2 className="w-8 h-8 text-violet-400" />
            </div>
          </div>
          <h1 className="text-3xl font-bold tracking-tight bg-gradient-to-r from-white via-violet-200 to-cyan-200 bg-clip-text text-transparent">
            RomVault
          </h1>
          <p className="text-sm text-slate-400 mt-1">
            Bibliothèque de ROMs ES-DE • ScreenScraper • RetroAchievements
          </p>
        </div>

        <div className="glass-card rounded-2xl p-7 shadow-2xl">
          {totpChallengeToken ? (
            <>
              <div className="mb-6">
                <div className="inline-flex items-center gap-2 px-3 py-1 rounded-full bg-emerald-500/10 border border-emerald-500/25 text-emerald-300 text-xs font-medium mb-3">
                  <Smartphone className="w-3.5 h-3.5" />
                  Vérification en 2 étapes
                </div>
                <h2 className="text-xl font-bold text-white">Code de sécurité (2FA)</h2>
                <p className="text-sm text-slate-400 mt-1">
                  Saisissez le code à 6 chiffres généré par votre application pour{' '}
                  <span className="text-white font-medium">{totpUsername}</span>, ou un code de
                  secours.
                </p>
              </div>

              {error && (
                <div className="mb-4 px-4 py-3 rounded-xl bg-rose-500/10 border border-rose-500/30 text-rose-300 text-sm">
                  {error}
                </div>
              )}

              <form onSubmit={handleTotpSubmit} className="space-y-4">
                <div>
                  <label className="block text-xs font-medium uppercase tracking-wider text-slate-400 mb-1.5">
                    Code TOTP ou code de secours
                  </label>
                  <input
                    type="text"
                    required
                    autoFocus
                    autoComplete="one-time-code"
                    value={totpCode}
                    onChange={(e) => setTotpCode(e.target.value)}
                    placeholder="123456 ou XXXX-XXXX"
                    className="w-full px-4 py-3 rounded-xl bg-slate-950/70 border border-white/10 text-white font-mono text-center text-lg tracking-widest placeholder-slate-600 focus:outline-none focus:border-emerald-500/60 focus:ring-2 focus:ring-emerald-500/20 transition"
                  />
                </div>

                <button
                  type="submit"
                  disabled={loading}
                  className="w-full py-3 px-4 rounded-xl bg-gradient-to-r from-emerald-600 to-cyan-600 hover:from-emerald-500 hover:to-cyan-500 disabled:opacity-50 text-white font-semibold shadow-lg shadow-emerald-600/25 flex items-center justify-center gap-2 transition cursor-pointer"
                >
                  {loading ? (
                    <span className="w-4 h-4 border-2 border-white/30 border-t-white rounded-full animate-spin" />
                  ) : (
                    <ShieldCheck className="w-4 h-4" />
                  )}
                  Vérifier et se connecter
                </button>

                <button
                  type="button"
                  onClick={() => {
                    setTotpChallengeToken(null);
                    setTotpCode('');
                    setError(null);
                  }}
                  className="w-full py-2.5 px-4 rounded-xl bg-white/5 hover:bg-white/10 text-slate-300 text-sm flex items-center justify-center gap-1.5 transition cursor-pointer"
                >
                  <ArrowLeft className="w-4 h-4" />
                  Retour à la connexion
                </button>
              </form>
            </>
          ) : (
            <>
              {needsSetup ? (
                <div className="mb-6">
                  <div className="inline-flex items-center gap-2 px-3 py-1 rounded-full bg-emerald-500/10 border border-emerald-500/25 text-emerald-300 text-xs font-medium mb-3">
                    <Wifi className="w-3.5 h-3.5" />
                    Premier lancement réseau local
                  </div>
                  <h2 className="text-xl font-bold text-white flex items-center gap-2">
                    <ShieldCheck className="w-5 h-5 text-violet-400" />
                    Créer le compte Administrateur
                  </h2>
                  <p className="text-sm text-slate-400 mt-1">
                    Configurez le premier compte administrateur pour sécuriser l’accès à votre
                    bibliothèque sur le réseau local.
                  </p>
                </div>
              ) : (
                <div className="mb-6">
                  <h2 className="text-xl font-bold text-white">Connexion</h2>
                  <p className="text-sm text-slate-400 mt-1">
                    Connectez-vous pour accéder à vos consoles et ROMs.
                  </p>
                </div>
              )}

              {error && (
                <div className="mb-4 px-4 py-3 rounded-xl bg-rose-500/10 border border-rose-500/30 text-rose-300 text-sm">
                  {error}
                </div>
              )}

              {/* Primary SSO / Authentik Button */}
              {!needsSetup && oidcEnabled && (
                <div className="space-y-4">
                  <button
                    type="button"
                    disabled={loading || passkeyLoading || ssoRedirecting}
                    onClick={handleOidcLogin}
                    className="w-full py-3.5 px-4 rounded-xl bg-gradient-to-r from-[#fd4b2d] via-orange-600 to-amber-500 hover:from-[#ff5b3f] hover:via-orange-500 hover:to-amber-400 disabled:opacity-60 text-white font-semibold shadow-lg shadow-orange-600/25 flex items-center justify-center gap-2.5 transition cursor-pointer"
                  >
                    {ssoRedirecting ? (
                      <span className="w-4 h-4 border-2 border-white/30 border-t-white rounded-full animate-spin" />
                    ) : (
                      <ShieldCheck className="w-5 h-5" />
                    )}
                    <span>
                      {ssoRedirecting
                        ? `Redirection vers ${providerName}…`
                        : `Continuer avec ${providerName} (SSO)`}
                    </span>
                  </button>

                  {!hideLocalForm && (
                    <div className="relative flex items-center py-1">
                      <div className="flex-grow border-t border-white/10" />
                      <span className="shrink-0 mx-3 text-[11px] uppercase tracking-wider font-semibold text-slate-500">
                        ou compte local
                      </span>
                      <div className="flex-grow border-t border-white/10" />
                    </div>
                  )}
                </div>
              )}

              {/* Local Username & Password Form */}
              {!hideLocalForm ? (
                <form onSubmit={handleSubmit} className="space-y-4">
                  {showEmergencyLocal && oidc?.disable_local_login && (
                    <div className="px-3 py-2 rounded-xl bg-amber-500/10 border border-amber-500/25 text-amber-200 text-xs flex items-center gap-2">
                      <KeyRound className="w-3.5 h-3.5 text-amber-400 shrink-0" />
                      <span>Accès local de secours activé.</span>
                    </div>
                  )}

                  <div>
                    <label className="block text-xs font-medium uppercase tracking-wider text-slate-400 mb-1.5">
                      Nom d’utilisateur
                    </label>
                    <div className="relative">
                      <UserIcon className="w-4 h-4 text-slate-500 absolute left-3.5 top-1/2 -translate-y-1/2" />
                      <input
                        type="text"
                        required
                        minLength={3}
                        autoFocus={!oidcEnabled}
                        autoComplete="username"
                        value={username}
                        onChange={(e) => setUsername(e.target.value)}
                        placeholder={needsSetup ? 'admin' : 'Votre identifiant'}
                        className="w-full pl-10 pr-4 py-2.5 rounded-xl bg-slate-950/70 border border-white/10 text-white placeholder-slate-500 focus:outline-none focus:border-violet-500/60 focus:ring-2 focus:ring-violet-500/20 transition"
                      />
                    </div>
                  </div>

                  <div>
                    <label className="block text-xs font-medium uppercase tracking-wider text-slate-400 mb-1.5">
                      Mot de passe
                    </label>
                    <div className="relative">
                      <Lock className="w-4 h-4 text-slate-500 absolute left-3.5 top-1/2 -translate-y-1/2" />
                      <input
                        type="password"
                        required
                        minLength={6}
                        autoComplete={needsSetup ? 'new-password' : 'current-password'}
                        value={password}
                        onChange={(e) => setPassword(e.target.value)}
                        placeholder="••••••••"
                        className="w-full pl-10 pr-4 py-2.5 rounded-xl bg-slate-950/70 border border-white/10 text-white placeholder-slate-500 focus:outline-none focus:border-violet-500/60 focus:ring-2 focus:ring-violet-500/20 transition"
                      />
                    </div>
                  </div>

                  {needsSetup && (
                    <div>
                      <label className="block text-xs font-medium uppercase tracking-wider text-slate-400 mb-1.5">
                        Confirmer le mot de passe
                      </label>
                      <div className="relative">
                        <Lock className="w-4 h-4 text-slate-500 absolute left-3.5 top-1/2 -translate-y-1/2" />
                        <input
                          type="password"
                          required
                          minLength={6}
                          autoComplete="new-password"
                          value={confirm}
                          onChange={(e) => setConfirm(e.target.value)}
                          placeholder="••••••••"
                          className="w-full pl-10 pr-4 py-2.5 rounded-xl bg-slate-950/70 border border-white/10 text-white placeholder-slate-500 focus:outline-none focus:border-violet-500/60 focus:ring-2 focus:ring-violet-500/20 transition"
                        />
                      </div>
                    </div>
                  )}

                  <button
                    type="submit"
                    disabled={loading || passkeyLoading || ssoRedirecting}
                    className="w-full mt-2 py-3 px-4 rounded-xl bg-gradient-to-r from-violet-600 to-indigo-600 hover:from-violet-500 hover:to-indigo-500 disabled:opacity-50 text-white font-semibold shadow-lg shadow-violet-600/25 flex items-center justify-center gap-2 transition cursor-pointer"
                  >
                    {loading ? (
                      <span className="w-4 h-4 border-2 border-white/30 border-t-white rounded-full animate-spin" />
                    ) : (
                      <Sparkles className="w-4 h-4" />
                    )}
                    {needsSetup ? 'Initialiser RomVault' : 'Se connecter'}
                  </button>
                </form>
              ) : (
                <div className="mt-4 text-center">
                  <p className="text-xs text-slate-400">
                    L&apos;authentification est centralisée via <strong>{providerName}</strong>.
                  </p>
                  <button
                    type="button"
                    onClick={() => setShowEmergencyLocal(true)}
                    className="mt-3 text-[11px] text-slate-500 hover:text-slate-300 underline transition cursor-pointer"
                  >
                    Accès administrateur local de secours
                  </button>
                </div>
              )}

              {!needsSetup && (!hideLocalForm || webAuthnAvailable) && (
                <div className="mt-5 pt-5 border-t border-white/10">
                  <button
                    type="button"
                    disabled={loading || passkeyLoading || ssoRedirecting}
                    onClick={handlePasskeyLogin}
                    className="w-full py-2.5 px-4 rounded-xl bg-white/[0.04] hover:bg-white/[0.08] border border-white/10 hover:border-cyan-500/40 disabled:opacity-50 text-slate-200 text-sm font-medium flex items-center justify-center gap-2 transition cursor-pointer"
                  >
                    {passkeyLoading ? (
                      <span className="w-4 h-4 border-2 border-cyan-400/30 border-t-cyan-400 rounded-full animate-spin" />
                    ) : (
                      <Fingerprint className="w-4 h-4 text-cyan-400" />
                    )}
                    Se connecter avec une clé d’authentification
                  </button>
                </div>
              )}
            </>
          )}
        </div>
      </div>
    </div>
  );
};
