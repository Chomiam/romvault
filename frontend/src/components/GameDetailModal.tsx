import React, { useEffect, useState } from 'react';
import {
  AlertTriangle,
  ArrowUpCircle,
  Calendar,
  Download,
  ExternalLink,
  FileCode2,
  Gamepad2,
  HardDrive,
  Image as ImageIcon,
  Link2,
  Loader2,
  Package,
  Pencil,
  RefreshCw,
  Save,
  Search,
  Star,
  Trash2,
  Trophy,
  Upload,
  Users,
  X,
} from 'lucide-react';
import { api, formatBytes } from '../api';
import { getBoxArtProfile } from '../boxArtFormat';
import type { Game, GameDetailResponse, MediaCandidate, User } from '../types';
import { LanguageChips, RegionBadges } from './RegionFlags';

interface Props {
  gameId: number;
  currentUser: User;
  onClose: () => void;
  onUpdated: () => void;
}

export const GameDetailModal: React.FC<Props> = ({
  gameId,
  currentUser,
  onClose,
  onUpdated,
}) => {
  const isAdmin = currentUser.role === 'admin';
  const canDownload = isAdmin || currentUser.can_download;
  const canEdit = isAdmin || currentUser.can_edit_metadata;
  const canDelete = isAdmin || currentUser.can_delete;
  const [data, setData] = useState<GameDetailResponse | null>(null);
  const [loading, setLoading] = useState(true);
  const [scraping, setScraping] = useState(false);
  const [checkingRa, setCheckingRa] = useState(false);
  const [customQuery, setCustomQuery] = useState('');
  const [showCustomScrape, setShowCustomScrape] = useState(false);
  const [showEditor, setShowEditor] = useState(false);
  const [editorTab, setEditorTab] = useState<'meta' | 'media' | 'link'>('meta');
  const [savingMeta, setSavingMeta] = useState(false);
  const [metaForm, setMetaForm] = useState({
    title: '',
    description: '',
    release_date: '',
    developer: '',
    publisher: '',
    genre: '',
    players: '',
    rating: '',
    region: '',
    languages: '',
    title_id: '',
  });
  const [mediaUrls, setMediaUrls] = useState({ box: '', ss: '', fanart: '' });
  const [mediaBusy, setMediaBusy] = useState<string | null>(null);
  const [mediaSearchQuery, setMediaSearchQuery] = useState('');
  const [mediaCandidates, setMediaCandidates] = useState<MediaCandidate[]>([]);
  const [searchingMedia, setSearchingMedia] = useState(false);
  const [applyingUrl, setApplyingUrl] = useState<string | null>(null);
  const [sameConsoleGames, setSameConsoleGames] = useState<Game[]>([]);
  const [convertTargetId, setConvertTargetId] = useState<string>('');
  const [convertKind, setConvertKind] = useState<'update' | 'dlc'>('update');
  const [converting, setConverting] = useState(false);

  const [showDeleteConfirm, setShowDeleteConfirm] = useState(false);
  const [deleting, setDeleting] = useState(false);
  const [deletingExtraId, setDeletingExtraId] = useState<number | null>(null);
  const [statusMsg, setStatusMsg] = useState<string | null>(null);
  const [errorMsg, setErrorMsg] = useState<string | null>(null);

  const load = async () => {
    setLoading(true);
    try {
      const res = await api.getGameDetail(gameId);
      setData(res);
      setCustomQuery(res.game.title);
      setMediaSearchQuery(res.game.title);
      setMetaForm({
        title: res.game.title || '',
        description: res.game.description || '',
        release_date: res.game.release_date || '',
        developer: res.game.developer || '',
        publisher: res.game.publisher || '',
        genre: res.game.genre || '',
        players: res.game.players || '',
        rating: res.game.rating != null ? String(res.game.rating) : '',
        region: res.game.region || '',
        languages: res.game.languages || '',
        title_id: res.game.title_id || '',
      });
    } catch (e) {
      setErrorMsg(e instanceof Error ? e.message : 'Erreur de chargement');
    } finally {
      setLoading(false);
    }
  };

  useEffect(() => {
    load();
  }, [gameId]);

  useEffect(() => {
    if (!showEditor || !data || !isAdmin) return;
    api
      .listGames({ system: data.game.system_id, sort: 'title' })
      .then((list) => setSameConsoleGames(list.filter((g) => g.id !== data.game.id)))
      .catch(() => {});
  }, [showEditor, data?.game.system_id, data?.game.id, isAdmin]);

  const handleSaveMeta = async (e: React.FormEvent) => {
    e.preventDefault();
    setSavingMeta(true);
    setErrorMsg(null);
    setStatusMsg(null);
    try {
      const parsedRating = metaForm.rating.trim() ? parseFloat(metaForm.rating) : null;
      await api.updateGame(gameId, {
        title: metaForm.title,
        description: metaForm.description,
        release_date: metaForm.release_date,
        developer: metaForm.developer,
        publisher: metaForm.publisher,
        genre: metaForm.genre,
        players: metaForm.players,
        rating: parsedRating !== null && !Number.isNaN(parsedRating) ? parsedRating : null,
        region: metaForm.region,
        languages: metaForm.languages,
        title_id: metaForm.title_id,
      });
      setStatusMsg('Métadonnées enregistrées !');
      await load();
      onUpdated();
    } catch (err) {
      setErrorMsg(err instanceof Error ? err.message : 'Erreur lors de la sauvegarde');
    } finally {
      setSavingMeta(false);
    }
  };

  const handleSearchMediaCandidates = async (overrideQuery?: string) => {
    setSearchingMedia(true);
    setErrorMsg(null);
    try {
      const q = (overrideQuery ?? mediaSearchQuery).trim();
      const list = await api.getGameMediaCandidates(gameId, q || undefined);
      setMediaCandidates(list);
    } catch (err) {
      setErrorMsg(err instanceof Error ? err.message : 'Erreur recherche médias');
    } finally {
      setSearchingMedia(false);
    }
  };

  useEffect(() => {
    if (showEditor && editorTab === 'media' && mediaCandidates.length === 0 && data) {
      handleSearchMediaCandidates(data.game.title);
    }
  }, [showEditor, editorTab, data?.game.id]);

  const handleApplyCandidate = async (url: string, kind: 'box' | 'ss' | 'fanart') => {
    setApplyingUrl(`${url}::${kind}`);
    setErrorMsg(null);
    setStatusMsg(null);
    try {
      await api.setGameMediaFromUrl(gameId, kind, url);
      setStatusMsg(
        `Image appliquée comme ${
          kind === 'box' ? 'Jaquette' : kind === 'ss' ? "Capture d'écran" : 'Fanart'
        } !`
      );
      await load();
      onUpdated();
    } catch (err) {
      setErrorMsg(err instanceof Error ? err.message : "Erreur d'application de l'image");
    } finally {
      setApplyingUrl(null);
    }
  };

  const handleUploadMedia = async (kind: 'box' | 'ss' | 'fanart', file: File | null) => {
    if (!file) return;
    setMediaBusy(kind);
    setErrorMsg(null);
    setStatusMsg(null);
    try {
      await api.uploadGameMedia(gameId, kind, file);
      setStatusMsg('Média mis à jour !');
      await load();
      onUpdated();
    } catch (err) {
      setErrorMsg(err instanceof Error ? err.message : 'Erreur upload image');
    } finally {
      setMediaBusy(null);
    }
  };

  const handleSetMediaUrl = async (kind: 'box' | 'ss' | 'fanart') => {
    const url = mediaUrls[kind].trim();
    if (!url) return;
    setMediaBusy(kind);
    setErrorMsg(null);
    setStatusMsg(null);
    try {
      await api.setGameMediaFromUrl(gameId, kind, url);
      setMediaUrls((prev) => ({ ...prev, [kind]: '' }));
      setStatusMsg('Image téléchargée et appliquée !');
      await load();
      onUpdated();
    } catch (err) {
      setErrorMsg(err instanceof Error ? err.message : 'Erreur téléchargement image');
    } finally {
      setMediaBusy(null);
    }
  };

  const handleDeleteMedia = async (kind: 'box' | 'ss' | 'fanart') => {
    setMediaBusy(kind);
    setErrorMsg(null);
    setStatusMsg(null);
    try {
      await api.deleteGameMedia(gameId, kind);
      setStatusMsg('Média supprimé.');
      await load();
      onUpdated();
    } catch (err) {
      setErrorMsg(err instanceof Error ? err.message : 'Erreur suppression média');
    } finally {
      setMediaBusy(null);
    }
  };

  const handleConvertToExtra = async () => {
    const targetId = parseInt(convertTargetId, 10);
    if (!targetId) return;
    setConverting(true);
    setErrorMsg(null);
    try {
      await api.convertGameToExtra(gameId, targetId, convertKind);
      onUpdated();
      onClose();
    } catch (err) {
      setErrorMsg(err instanceof Error ? err.message : 'Erreur lors du rattachement');
    } finally {
      setConverting(false);
    }
  };

  const handleScrape = async (query?: string) => {
    setScraping(true);
    setErrorMsg(null);
    setStatusMsg(null);
    try {
      const res = await api.scrapeGame(gameId, query);
      if (res.found) {
        setStatusMsg('Métadonnées et jaquettes mises à jour depuis ScreenScraper !');
        await load();
        onUpdated();
      } else {
        setErrorMsg('Aucun jeu correspondant trouvé sur ScreenScraper. Essayez une recherche manuelle.');
        setShowCustomScrape(true);
      }
    } catch (e) {
      setErrorMsg(e instanceof Error ? e.message : 'Erreur ScreenScraper');
    } finally {
      setScraping(false);
    }
  };

  const handleCheckRa = async () => {
    setCheckingRa(true);
    setErrorMsg(null);
    setStatusMsg(null);
    try {
      const res = await api.checkGameRa(gameId);
      if (res.matched) {
        setStatusMsg(
          `RetroAchievements trouvé : ${res.achievements_count} succès (${res.points} pts) !`
        );
      } else {
        setStatusMsg('Aucun set RetroAchievements trouvé pour cette ROM.');
      }
      await load();
      onUpdated();
    } catch (e) {
      setErrorMsg(e instanceof Error ? e.message : 'Erreur RetroAchievements');
    } finally {
      setCheckingRa(false);
    }
  };

  const handleConfirmDelete = async () => {
    setDeleting(true);
    setErrorMsg(null);
    try {
      await api.deleteGame(gameId, true);
      setShowDeleteConfirm(false);
      onUpdated();
      onClose();
    } catch (e) {
      setShowDeleteConfirm(false);
      setErrorMsg(e instanceof Error ? e.message : 'Erreur de suppression');
    } finally {
      setDeleting(false);
    }
  };

  const handleDeleteExtra = async (extraId: number, label: string) => {
    if (!window.confirm(`Supprimer définitivement « ${label} » du disque ?`)) return;
    setDeletingExtraId(extraId);
    setErrorMsg(null);
    try {
      await api.deleteExtra(extraId);
      await load();
      onUpdated();
    } catch (e) {
      setErrorMsg(e instanceof Error ? e.message : 'Erreur lors de la suppression');
    } finally {
      setDeletingExtraId(null);
    }
  };

  const accent = data?.console?.accent_color || '#7c3aed';
  const backdrop = data?.game.fanart_url || data?.game.screenshot_url || data?.game.box_art_url;

  return (
    <div
      className="fixed inset-0 z-50 flex items-center justify-center p-4 bg-black/75 backdrop-blur-md"
      onClick={onClose}
    >
      <div
        className="w-full max-w-4xl max-h-[90vh] overflow-y-auto glass-card rounded-3xl shadow-2xl relative border border-white/15"
        onClick={(e) => e.stopPropagation()}
      >
        <button
          onClick={onClose}
          className="absolute top-4 right-4 z-30 w-9 h-9 rounded-full bg-black/60 hover:bg-black/85 border border-white/15 text-slate-200 flex items-center justify-center transition cursor-pointer"
        >
          <X className="w-5 h-5" />
        </button>

        {loading || !data ? (
          <div className="p-16 flex flex-col items-center justify-center gap-3 text-slate-400">
            <div className="w-8 h-8 border-2 border-violet-500/30 border-t-violet-400 rounded-full animate-spin" />
            <span>Chargement de la fiche...</span>
          </div>
        ) : (
          <>
            {/* Cinematic Hero Header */}
            <div className="relative h-56 sm:h-64 overflow-hidden">
              {backdrop ? (
                <img
                  src={backdrop}
                  alt=""
                  className="w-full h-full object-cover scale-105 blur-[3px] opacity-45"
                />
              ) : (
                <div
                  className="w-full h-full"
                  style={{
                    background: `radial-gradient(ellipse at top, ${accent}40, #0a0e1a 80%)`,
                  }}
                />
              )}
              <div className="absolute inset-0 bg-gradient-to-t from-[#0d1120] via-[#0d1120]/60 to-transparent" />

              <div className="absolute inset-x-0 bottom-0 p-6 flex items-end gap-5">
                {/* Box Art adapted to console box shape */}
                <div
                  className={`relative ${getBoxArtProfile(data.game.system_id).modalBoxClass} rounded-2xl overflow-hidden bg-slate-950 border border-white/15 shadow-2xl shrink-0 flex items-center justify-center`}
                >
                  {data.game.box_art_url || data.game.screenshot_url ? (
                    <>
                      <img
                        src={data.game.box_art_url || data.game.screenshot_url || ''}
                        alt=""
                        aria-hidden="true"
                        className="pointer-events-none absolute inset-0 w-full h-full object-cover scale-115 blur-lg opacity-35"
                      />
                      <img
                        src={data.game.box_art_url || data.game.screenshot_url || ''}
                        alt={data.game.title}
                        className="relative z-[1] w-full h-full object-contain"
                      />
                    </>
                  ) : (
                    <Gamepad2 className="w-10 h-10 opacity-50" style={{ color: accent }} />
                  )}
                </div>

                <div className="min-w-0 flex-1 pb-1">
                  <div className="flex flex-wrap items-center gap-2 mb-2">
                    <span
                      className="px-2.5 py-0.5 rounded-full text-xs font-bold uppercase tracking-wider text-white"
                      style={{ backgroundColor: accent }}
                    >
                      {data.console?.name || data.game.system_id}
                    </span>
                    <RegionBadges region={data.game.region} languages={data.game.languages} />
                    {data.game.genre && (
                      <span className="px-2.5 py-0.5 rounded-full text-xs bg-white/10 text-slate-200">
                        {data.game.genre}
                      </span>
                    )}
                    {data.game.rating != null && data.game.rating > 0 && (
                      <span className="inline-flex items-center gap-1 px-2.5 py-0.5 rounded-full text-xs bg-amber-500/20 text-amber-300 font-semibold">
                        <Star className="w-3.5 h-3.5 fill-amber-400 text-amber-400" />
                        {data.game.rating.toFixed(1)} / 5
                      </span>
                    )}
                  </div>
                  <h2 className="text-2xl sm:text-3xl font-bold text-white leading-tight truncate">
                    {data.game.title}
                  </h2>
                  <p className="text-xs font-mono text-slate-400 mt-1 truncate">
                    {data.game.filename}
                  </p>
                </div>
              </div>
            </div>

            {/* Body */}
            <div className="p-6 space-y-6">
              {/* Action Bar */}
              <div className="flex flex-wrap items-center gap-3">
                {canDownload && !data.game.file_path.startsWith('pending://') ? (
                  <a
                    href={`/api/games/${data.game.id}/download`}
                    className="px-5 py-2.5 rounded-xl bg-gradient-to-r from-violet-600 to-indigo-600 hover:from-violet-500 hover:to-indigo-500 text-white font-semibold text-sm shadow-lg shadow-violet-600/25 flex items-center gap-2 transition"
                  >
                    <Download className="w-4 h-4" />
                    Télécharger le jeu ({formatBytes(data.game.file_size)})
                  </a>
                ) : data.game.file_path.startsWith('pending://') ? (
                  <span className="px-4 py-2.5 rounded-xl bg-amber-500/15 border border-amber-500/30 text-amber-300 text-xs font-semibold">
                    Jeu de base non encore importé (contenus additionnels disponibles ci-dessous)
                  </span>
                ) : null}

                {canEdit && (
                  <>
                    <button
                      onClick={() => handleScrape()}
                      disabled={scraping}
                      className="px-4 py-2.5 rounded-xl bg-white/5 hover:bg-white/10 border border-white/10 text-slate-200 text-sm font-medium flex items-center gap-2 transition cursor-pointer disabled:opacity-50"
                    >
                      <RefreshCw className={`w-4 h-4 ${scraping ? 'animate-spin' : ''}`} />
                      {scraping ? 'Scraping...' : 'Scraper (ScreenScraper)'}
                    </button>

                    <button
                      onClick={() => setShowCustomScrape((v) => !v)}
                      className="px-3.5 py-2.5 rounded-xl bg-white/5 hover:bg-white/10 border border-white/10 text-slate-300 text-sm flex items-center gap-1.5 transition cursor-pointer"
                      title="Recherche manuelle ScreenScraper"
                    >
                      <Search className="w-4 h-4" />
                      Recherche manuelle
                    </button>
                  </>
                )}

                <button
                  onClick={handleCheckRa}
                  disabled={checkingRa}
                  className="px-4 py-2.5 rounded-xl bg-amber-500/15 hover:bg-amber-500/25 border border-amber-500/30 text-amber-300 text-sm font-medium flex items-center gap-2 transition cursor-pointer disabled:opacity-50"
                >
                  <Trophy className={`w-4 h-4 ${checkingRa ? 'animate-pulse' : ''}`} />
                  {checkingRa ? 'Vérification...' : 'Vérifier RetroAchievements'}
                </button>

                {canEdit && (
                  <button
                    onClick={() => setShowEditor((v) => !v)}
                    className={`px-4 py-2.5 rounded-xl border text-sm font-medium flex items-center gap-2 transition cursor-pointer ${
                      showEditor
                        ? 'bg-violet-600/25 border-violet-500/45 text-violet-200'
                        : 'bg-white/5 hover:bg-white/10 border-white/10 text-slate-200'
                    }`}
                  >
                    <Pencil className="w-4 h-4" />
                    Modifier
                  </button>
                )}

                {canDelete && (
                  <button
                    onClick={() => setShowDeleteConfirm(true)}
                    className="ml-auto px-4 py-2.5 rounded-xl bg-rose-500/15 hover:bg-rose-500/25 border border-rose-500/35 text-rose-300 text-sm font-semibold flex items-center gap-2 transition cursor-pointer"
                  >
                    <Trash2 className="w-4 h-4" />
                    Supprimer
                  </button>
                )}
              </div>

              {/* Metadata, Media & Extra Linker Editor */}
              {showEditor && (
                <div className="rounded-2xl bg-slate-950/80 border border-violet-500/30 p-5 space-y-4">
                  <div className="flex flex-wrap items-center gap-2 border-b border-white/10 pb-3">
                    <button
                      type="button"
                      onClick={() => setEditorTab('meta')}
                      className={`px-3.5 py-1.5 rounded-lg text-xs font-semibold flex items-center gap-1.5 cursor-pointer transition ${
                        editorTab === 'meta'
                          ? 'bg-violet-600 text-white'
                          : 'bg-white/5 text-slate-400 hover:text-white'
                      }`}
                    >
                      <Pencil className="w-3.5 h-3.5" />
                      Métadonnées
                    </button>
                    <button
                      type="button"
                      onClick={() => setEditorTab('media')}
                      className={`px-3.5 py-1.5 rounded-lg text-xs font-semibold flex items-center gap-1.5 cursor-pointer transition ${
                        editorTab === 'media'
                          ? 'bg-violet-600 text-white'
                          : 'bg-white/5 text-slate-400 hover:text-white'
                      }`}
                    >
                      <ImageIcon className="w-3.5 h-3.5" />
                      Médias (Jaquette / Capture / Fanart)
                    </button>
                    {isAdmin && (
                      <button
                        type="button"
                        onClick={() => setEditorTab('link')}
                        className={`px-3.5 py-1.5 rounded-lg text-xs font-semibold flex items-center gap-1.5 cursor-pointer transition ${
                          editorTab === 'link'
                            ? 'bg-cyan-600 text-white'
                            : 'bg-white/5 text-slate-400 hover:text-white'
                        }`}
                      >
                        <Link2 className="w-3.5 h-3.5" />
                        Rattacher comme Update / DLC
                      </button>
                    )}
                  </div>

                  {editorTab === 'meta' && (
                    <form onSubmit={handleSaveMeta} className="space-y-3">
                      <div className="grid grid-cols-1 sm:grid-cols-2 gap-3">
                        <EditInput
                          label="Titre"
                          value={metaForm.title}
                          onChange={(v) => setMetaForm({ ...metaForm, title: v })}
                        />
                        <EditInput
                          label="TitleID (optionnel)"
                          value={metaForm.title_id}
                          onChange={(v) => setMetaForm({ ...metaForm, title_id: v })}
                          placeholder="0100..."
                        />
                        <EditInput
                          label="Développeur"
                          value={metaForm.developer}
                          onChange={(v) => setMetaForm({ ...metaForm, developer: v })}
                        />
                        <EditInput
                          label="Éditeur"
                          value={metaForm.publisher}
                          onChange={(v) => setMetaForm({ ...metaForm, publisher: v })}
                        />
                        <EditInput
                          label="Genre"
                          value={metaForm.genre}
                          onChange={(v) => setMetaForm({ ...metaForm, genre: v })}
                        />
                        <div className="grid grid-cols-2 gap-2">
                          <EditInput
                            label="Région (EU, FR, US, JP, WORLD)"
                            value={metaForm.region}
                            onChange={(v) => setMetaForm({ ...metaForm, region: v })}
                            placeholder="EU"
                          />
                          <EditInput
                            label="Langues (EN,FR,DE,ES,IT)"
                            value={metaForm.languages}
                            onChange={(v) => setMetaForm({ ...metaForm, languages: v })}
                            placeholder="EN,FR,DE,ES,IT"
                          />
                        </div>
                        <div className="grid grid-cols-3 gap-2">
                          <EditInput
                            label="Sortie"
                            value={metaForm.release_date}
                            onChange={(v) => setMetaForm({ ...metaForm, release_date: v })}
                            placeholder="2025"
                          />
                          <EditInput
                            label="Joueurs"
                            value={metaForm.players}
                            onChange={(v) => setMetaForm({ ...metaForm, players: v })}
                            placeholder="1-4"
                          />
                          <EditInput
                            label="Note /5"
                            value={metaForm.rating}
                            onChange={(v) => setMetaForm({ ...metaForm, rating: v })}
                            placeholder="4.5"
                          />
                        </div>
                      </div>
                      <div>
                        <label className="block text-[11px] font-semibold uppercase tracking-wider text-slate-400 mb-1">
                          Synopsis
                        </label>
                        <textarea
                          rows={4}
                          value={metaForm.description}
                          onChange={(e) => setMetaForm({ ...metaForm, description: e.target.value })}
                          className="w-full px-3 py-2 rounded-xl bg-slate-900 border border-white/10 text-sm text-white focus:outline-none focus:border-violet-500"
                        />
                      </div>
                      <div className="flex justify-end">
                        <button
                          type="submit"
                          disabled={savingMeta}
                          className="px-4 py-2 rounded-xl bg-violet-600 hover:bg-violet-500 text-white text-sm font-semibold flex items-center gap-2 cursor-pointer disabled:opacity-50"
                        >
                          {savingMeta ? <Loader2 className="w-4 h-4 animate-spin" /> : <Save className="w-4 h-4" />}
                          Enregistrer les métadonnées
                        </button>
                      </div>
                    </form>
                  )}

                  {editorTab === 'media' && (
                    <div className="space-y-5">
                      <div className="grid grid-cols-1 md:grid-cols-3 gap-4">
                        {(
                          [
                            { kind: 'box', label: 'Jaquette (Box Art)', current: data.game.box_art_url },
                            { kind: 'ss', label: 'Capture d’écran', current: data.game.screenshot_url },
                            { kind: 'fanart', label: 'Arrière-plan (Fanart)', current: data.game.fanart_url },
                          ] as const
                        ).map((slot) => (
                          <div
                            key={slot.kind}
                            className="p-3.5 rounded-xl bg-slate-900/80 border border-white/10 space-y-3 flex flex-col justify-between"
                          >
                            <div>
                              <div className="flex items-center justify-between mb-2">
                                <span className="text-xs font-bold text-white">{slot.label}</span>
                                {slot.current && (
                                  <button
                                    type="button"
                                    disabled={mediaBusy === slot.kind}
                                    onClick={() => handleDeleteMedia(slot.kind)}
                                    className="text-[11px] text-rose-400 hover:text-rose-300 flex items-center gap-1 cursor-pointer"
                                  >
                                    <Trash2 className="w-3 h-3" />
                                    Supprimer
                                  </button>
                                )}
                              </div>

                              <div className="h-32 rounded-lg bg-slate-950 border border-white/8 flex items-center justify-center overflow-hidden mb-3">
                                {slot.current ? (
                                  <img
                                    src={slot.current}
                                    alt={slot.label}
                                    className="w-full h-full object-contain"
                                  />
                                ) : (
                                  <span className="text-xs text-slate-600">Aucune image</span>
                                )}
                              </div>
                            </div>

                            <div className="space-y-2">
                              <label className="w-full py-2 px-3 rounded-lg bg-violet-600/20 hover:bg-violet-600/35 border border-violet-500/35 text-violet-200 text-xs font-semibold flex items-center justify-center gap-1.5 cursor-pointer transition">
                                {mediaBusy === slot.kind ? (
                                  <Loader2 className="w-3.5 h-3.5 animate-spin" />
                                ) : (
                                  <Upload className="w-3.5 h-3.5" />
                                )}
                                Importer un fichier image
                                <input
                                  type="file"
                                  accept="image/*"
                                  className="hidden"
                                  onChange={(e) =>
                                    handleUploadMedia(slot.kind, e.target.files?.[0] || null)
                                  }
                                />
                              </label>

                              <div className="flex gap-1.5">
                                <input
                                  type="url"
                                  value={mediaUrls[slot.kind]}
                                  onChange={(e) =>
                                    setMediaUrls((prev) => ({ ...prev, [slot.kind]: e.target.value }))
                                  }
                                  placeholder="Ou coller une URL https://..."
                                  className="flex-1 min-w-0 px-2.5 py-1.5 rounded-lg bg-slate-950 border border-white/10 text-[11px] text-white placeholder-slate-600 focus:outline-none focus:border-violet-500"
                                />
                                <button
                                  type="button"
                                  disabled={mediaBusy === slot.kind || !mediaUrls[slot.kind].trim()}
                                  onClick={() => handleSetMediaUrl(slot.kind)}
                                  className="px-2.5 py-1.5 rounded-lg bg-white/10 hover:bg-white/20 text-white text-[11px] font-semibold cursor-pointer disabled:opacity-40"
                                >
                                  OK
                                </button>
                              </div>
                            </div>
                          </div>
                        ))}
                      </div>

                      {/* Online Media Picker Gallery */}
                      <div className="rounded-xl bg-slate-900/60 border border-white/10 p-4 space-y-3">
                        <div className="flex flex-col sm:flex-row sm:items-center justify-between gap-2.5">
                          <div>
                            <h4 className="text-xs font-bold uppercase tracking-wider text-cyan-300">
                              Médias trouvés en ligne (sélection en 1 clic)
                            </h4>
                            <p className="text-[11px] text-slate-400">
                              Libretro Thumbnails • Wikipedia (EN/FR) • ScreenScraper
                            </p>
                          </div>
                          <div className="flex gap-2">
                            <input
                              type="text"
                              value={mediaSearchQuery}
                              onChange={(e) => setMediaSearchQuery(e.target.value)}
                              onKeyDown={(e) => {
                                if (e.key === 'Enter') {
                                  e.preventDefault();
                                  handleSearchMediaCandidates();
                                }
                              }}
                              placeholder="Nom du jeu à chercher..."
                              className="px-3 py-1.5 rounded-lg bg-slate-950 border border-white/10 text-xs text-white w-52 focus:outline-none focus:border-cyan-500"
                            />
                            <button
                              type="button"
                              disabled={searchingMedia}
                              onClick={() => handleSearchMediaCandidates()}
                              className="px-3 py-1.5 rounded-lg bg-cyan-600 hover:bg-cyan-500 text-white text-xs font-semibold flex items-center gap-1.5 cursor-pointer disabled:opacity-50"
                            >
                              {searchingMedia ? (
                                <Loader2 className="w-3.5 h-3.5 animate-spin" />
                              ) : (
                                <Search className="w-3.5 h-3.5" />
                              )}
                              Rechercher
                            </button>
                          </div>
                        </div>

                        {searchingMedia ? (
                          <div className="py-8 flex items-center justify-center gap-2 text-xs text-slate-400">
                            <Loader2 className="w-4 h-4 animate-spin text-cyan-400" />
                            Recherche des jaquettes et captures en ligne...
                          </div>
                        ) : mediaCandidates.length === 0 ? (
                          <div className="py-6 text-center text-xs text-slate-500">
                            Aucun média trouvé pour cette recherche. Essayez un titre simplifié (ex. sans sous-titre).
                          </div>
                        ) : (
                          <div className="grid grid-cols-2 sm:grid-cols-3 md:grid-cols-4 gap-3 max-h-80 overflow-y-auto pr-1">
                            {mediaCandidates.map((cand) => (
                              <div
                                key={cand.url}
                                className="rounded-xl bg-slate-950/85 border border-white/10 overflow-hidden flex flex-col justify-between group"
                              >
                                <div className="relative h-32 bg-black/60 flex items-center justify-center p-1.5">
                                  <img
                                    src={cand.url}
                                    alt={cand.label}
                                    loading="lazy"
                                    className="max-h-full max-w-full object-contain"
                                  />
                                  <span className="absolute top-1.5 left-1.5 px-1.5 py-0.5 rounded bg-black/75 border border-white/10 text-[9px] font-bold uppercase text-cyan-300">
                                    {cand.source}
                                  </span>
                                </div>
                                <div className="p-2 space-y-2 border-t border-white/8">
                                  <div
                                    title={cand.label}
                                    className="text-[10px] text-slate-300 truncate"
                                  >
                                    {cand.label}
                                  </div>
                                  <div className="grid grid-cols-3 gap-1">
                                    {(
                                      [
                                        { k: 'box', t: 'Jaq.' },
                                        { k: 'ss', t: 'Capt.' },
                                        { k: 'fanart', t: 'Fond' },
                                      ] as const
                                    ).map((btn) => {
                                      const busy = applyingUrl === `${cand.url}::${btn.k}`;
                                      return (
                                        <button
                                          key={btn.k}
                                          type="button"
                                          disabled={applyingUrl !== null}
                                          onClick={() => handleApplyCandidate(cand.url, btn.k)}
                                          className={`py-1 rounded text-[10px] font-semibold transition cursor-pointer disabled:opacity-40 ${
                                            cand.suggested_kind === btn.k
                                              ? 'bg-violet-600 hover:bg-violet-500 text-white'
                                              : 'bg-white/8 hover:bg-white/18 text-slate-300'
                                          }`}
                                        >
                                          {busy ? '...' : btn.t}
                                        </button>
                                      );
                                    })}
                                  </div>
                                </div>
                              </div>
                            ))}
                          </div>
                        )}
                      </div>
                    </div>
                  )}

                  {editorTab === 'link' && isAdmin && (
                    <div className="space-y-3">
                      <p className="text-xs text-slate-300">
                        Si cette fiche est en réalité une <strong>Mise à jour</strong>, un <strong>DLC</strong> ou un doublon contenant des DLC mal rattachés, sélectionnez le <strong>jeu de base cible</strong> : tous ses fichiers seront fusionnés sur la fiche du jeu cible.
                      </p>
                      <div className="grid grid-cols-1 sm:grid-cols-3 gap-3">
                        <select
                          value={convertTargetId}
                          onChange={(e) => setConvertTargetId(e.target.value)}
                          className="sm:col-span-2 px-3 py-2 rounded-xl bg-slate-900 border border-white/15 text-sm text-white"
                        >
                          <option value="">-- Choisir le jeu cible ({data.console?.short_name}) --</option>
                          {sameConsoleGames.map((g) => (
                            <option key={g.id} value={g.id}>
                              {g.title}
                            </option>
                          ))}
                        </select>
                        <select
                          value={convertKind}
                          onChange={(e) => setConvertKind(e.target.value as 'update' | 'dlc')}
                          className="px-3 py-2 rounded-xl bg-slate-900 border border-white/15 text-sm text-white"
                        >
                          <option value="update">Mise à jour (Update)</option>
                          <option value="dlc">DLC / Contenu additionnel</option>
                        </select>
                      </div>
                      <div className="flex justify-end">
                        <button
                          type="button"
                          disabled={!convertTargetId || converting}
                          onClick={handleConvertToExtra}
                          className="px-4 py-2 rounded-xl bg-cyan-600 hover:bg-cyan-500 disabled:opacity-40 text-white text-sm font-semibold flex items-center gap-2 cursor-pointer"
                        >
                          {converting ? <Loader2 className="w-4 h-4 animate-spin" /> : <Link2 className="w-4 h-4" />}
                          Fusionner & Rattacher à ce jeu
                        </button>
                      </div>
                    </div>
                  )}
                </div>
              )}

              {showCustomScrape && (
                <div className="flex gap-2 p-3 rounded-xl bg-slate-950/70 border border-white/10">
                  <input
                    type="text"
                    value={customQuery}
                    onChange={(e) => setCustomQuery(e.target.value)}
                    placeholder="Nom du jeu à rechercher sur ScreenScraper..."
                    className="flex-1 px-3 py-2 rounded-lg bg-slate-900 border border-white/10 text-sm text-white focus:outline-none focus:border-violet-500"
                  />
                  <button
                    onClick={() => handleScrape(customQuery)}
                    disabled={scraping || !customQuery.trim()}
                    className="px-4 py-2 rounded-lg bg-violet-600 hover:bg-violet-500 text-white text-sm font-medium cursor-pointer disabled:opacity-50"
                  >
                    Rechercher
                  </button>
                </div>
              )}

              {statusMsg && (
                <div className="px-4 py-3 rounded-xl bg-emerald-500/10 border border-emerald-500/30 text-emerald-300 text-sm">
                  {statusMsg}
                </div>
              )}
              {errorMsg && (
                <div className="px-4 py-3 rounded-xl bg-rose-500/10 border border-rose-500/30 text-rose-300 text-sm">
                  {errorMsg}
                </div>
              )}

              {/* Synopsis & Metadata Grid */}
              <div className="grid grid-cols-1 md:grid-cols-3 gap-5">
                <div className="md:col-span-2 space-y-4">
                  <div>
                    <h3 className="text-xs font-semibold uppercase tracking-wider text-slate-400 mb-2">
                      Synopsis
                    </h3>
                    <p className="text-sm text-slate-300 leading-relaxed whitespace-pre-line">
                      {data.game.description ||
                        'Aucune description disponible. Lancez un scraping ScreenScraper pour enrichir cette fiche.'}
                    </p>
                  </div>

                  {data.game.screenshot_url && (
                    <div>
                      <h3 className="text-xs font-semibold uppercase tracking-wider text-slate-400 mb-2">
                        Capture d’écran
                      </h3>
                      <img
                        src={data.game.screenshot_url}
                        alt="Screenshot"
                        className="rounded-2xl border border-white/10 max-h-60 object-contain bg-black"
                      />
                    </div>
                  )}
                </div>

                {/* Technical & Game Info */}
                <div className="space-y-3 p-4 rounded-2xl bg-slate-950/60 border border-white/8 text-sm h-fit">
                  <h3 className="text-xs font-semibold uppercase tracking-wider text-slate-400 mb-2">
                    Informations
                  </h3>
                  <InfoRow icon={<Calendar className="w-3.5 h-3.5" />} label="Sortie" value={data.game.release_date || '—'} />
                  <InfoRow icon={<Gamepad2 className="w-3.5 h-3.5" />} label="Développeur" value={data.game.developer || '—'} />
                  <InfoRow icon={<Gamepad2 className="w-3.5 h-3.5" />} label="Éditeur" value={data.game.publisher || '—'} />
                  <InfoRow icon={<Users className="w-3.5 h-3.5" />} label="Joueurs" value={data.game.players || '—'} />
                  <InfoRow icon={<HardDrive className="w-3.5 h-3.5" />} label="Taille" value={formatBytes(data.game.file_size)} />
                  <div className="flex items-start justify-between gap-2 pt-1">
                    <span className="text-slate-400 text-xs shrink-0">Langues</span>
                    <LanguageChips languages={data.game.languages} />
                  </div>

                  <div className="pt-2 border-t border-white/10 space-y-1.5">
                    <div className="text-[11px] font-semibold uppercase tracking-wider text-slate-500 flex items-center gap-1.5">
                      <FileCode2 className="w-3.5 h-3.5" /> Empreintes ROM
                    </div>
                    {data.game.crc32 && (
                      <div className="text-[11px] font-mono text-slate-400 truncate">
                        CRC32: <span className="text-slate-200">{data.game.crc32}</span>
                      </div>
                    )}
                    {data.game.md5 && (
                      <div className="text-[11px] font-mono text-slate-400 truncate">
                        MD5: <span className="text-slate-200">{data.game.md5}</span>
                      </div>
                    )}
                    <div className="text-[11px] font-mono text-slate-500 break-all pt-1">
                      {data.game.file_path}
                    </div>
                  </div>
                </div>
              </div>

              {/* Available Content: Updates & DLCs */}
              {data.extras && data.extras.length > 0 && (
                <div className="rounded-2xl bg-gradient-to-br from-cyan-500/8 via-slate-950/80 to-fuchsia-500/8 border border-white/12 p-5 space-y-4">
                  <div className="flex flex-wrap items-center justify-between gap-3">
                    <div className="flex items-center gap-3">
                      <div className="w-10 h-10 rounded-xl bg-cyan-500/15 border border-cyan-500/30 flex items-center justify-center">
                        <Package className="w-5 h-5 text-cyan-400" />
                      </div>
                      <div>
                        <h3 className="font-bold text-white flex items-center gap-2">
                          Contenu disponible
                          <span className="px-2 py-0.5 rounded-full text-xs bg-white/10 text-slate-200 font-semibold">
                            {data.extras.length} élément{data.extras.length > 1 ? 's' : ''}
                          </span>
                        </h3>
                        <p className="text-xs text-slate-400">
                          Mises à jour et DLC regroupés pour ce jeu.
                        </p>
                      </div>
                    </div>
                  </div>

                  <div className="space-y-2.5">
                    {data.extras.map((ex) => {
                      const isUpdate = ex.kind === 'update';
                      return (
                        <div
                          key={ex.id}
                          className="flex flex-wrap items-center justify-between gap-3 p-3 rounded-xl bg-slate-950/75 border border-white/8 hover:border-white/15 transition"
                        >
                          <div className="flex items-center gap-3 min-w-0 flex-1">
                            <div
                              className={`w-9 h-9 rounded-lg flex items-center justify-center shrink-0 border ${
                                isUpdate
                                  ? 'bg-cyan-500/15 border-cyan-500/30 text-cyan-300'
                                  : 'bg-fuchsia-500/15 border-fuchsia-500/30 text-fuchsia-300'
                              }`}
                            >
                              {isUpdate ? (
                                <ArrowUpCircle className="w-4 h-4" />
                              ) : (
                                <Package className="w-4 h-4" />
                              )}
                            </div>
                            <div className="min-w-0 flex-1">
                              <div className="flex flex-wrap items-center gap-2">
                                <span
                                  className={`px-2 py-0.5 rounded text-[10px] font-bold uppercase ${
                                    isUpdate
                                      ? 'bg-cyan-500/20 text-cyan-300'
                                      : 'bg-fuchsia-500/20 text-fuchsia-300'
                                  }`}
                                >
                                  {isUpdate ? 'Update' : 'DLC'}
                                </span>
                                <span className="text-sm font-semibold text-white truncate">
                                  {ex.title}
                                </span>
                                {ex.version && (
                                  <span className="text-[11px] font-mono text-cyan-300">
                                    {ex.version}
                                  </span>
                                )}
                                {ex.title_id && (
                                  <span className="text-[10px] font-mono text-slate-500">
                                    [{ex.title_id}]
                                  </span>
                                )}
                              </div>
                              <div className="text-[11px] font-mono text-slate-400 truncate mt-0.5">
                                {ex.filename} • {formatBytes(ex.file_size)}
                              </div>
                            </div>
                          </div>

                          <div className="flex items-center gap-2 shrink-0">
                            <a
                              href={`/api/extras/${ex.id}/download`}
                              className="px-3 py-1.5 rounded-lg bg-white/8 hover:bg-violet-600 text-slate-100 text-xs font-semibold flex items-center gap-1.5 transition"
                            >
                              <Download className="w-3.5 h-3.5" />
                              Télécharger
                            </a>
                            {isAdmin && (
                              <button
                                onClick={() => handleDeleteExtra(ex.id, ex.title)}
                                disabled={deletingExtraId === ex.id}
                                className="p-1.5 rounded-lg bg-rose-500/10 hover:bg-rose-500/25 text-rose-300 transition cursor-pointer disabled:opacity-50"
                                title="Supprimer du disque"
                              >
                                {deletingExtraId === ex.id ? (
                                  <Loader2 className="w-3.5 h-3.5 animate-spin" />
                                ) : (
                                  <Trash2 className="w-3.5 h-3.5" />
                                )}
                              </button>
                            )}
                          </div>
                        </div>
                      );
                    })}
                  </div>
                </div>
              )}

              {/* RetroAchievements Section */}
              <div className="rounded-2xl bg-gradient-to-br from-amber-500/8 via-slate-950/80 to-slate-950/80 border border-amber-500/20 p-5">
                <div className="flex flex-wrap items-center justify-between gap-3 mb-4">
                  <div className="flex items-center gap-3">
                    <div className="w-10 h-10 rounded-xl bg-amber-500/15 border border-amber-500/30 flex items-center justify-center">
                      <Trophy className="w-5 h-5 text-amber-400" />
                    </div>
                    <div>
                      <h3 className="font-bold text-white flex items-center gap-2">
                        RetroAchievements
                        {data.game.ra_achievements_count > 0 && (
                          <span className="px-2 py-0.5 rounded-full text-xs bg-amber-500 text-slate-950 font-bold">
                            {data.game.ra_achievements_count} succès • {data.game.ra_points} pts
                          </span>
                        )}
                      </h3>
                      <p className="text-xs text-slate-400">
                        {data.game.ra_achievements_count > 0
                          ? 'Ce jeu dispose de succès communautaires RetroAchievements.'
                          : data.game.ra_checked
                          ? 'Aucun set RetroAchievements détecté pour cette ROM.'
                          : data.ra_configured
                          ? 'Cliquez sur « Vérifier RetroAchievements » pour rechercher les succès.'
                          : 'Configurez votre clé API RetroAchievements dans Configuration pour activer la détection.'}
                      </p>
                    </div>
                  </div>

                  {data.game.ra_game_id && (
                    <a
                      href={`https://retroachievements.org/game/${data.game.ra_game_id}`}
                      target="_blank"
                      rel="noreferrer"
                      className="px-3.5 py-2 rounded-xl bg-amber-500/15 hover:bg-amber-500/25 border border-amber-500/30 text-amber-300 text-xs font-semibold flex items-center gap-1.5 transition"
                    >
                      Voir sur RetroAchievements
                      <ExternalLink className="w-3.5 h-3.5" />
                    </a>
                  )}
                </div>

                {data.achievements.length > 0 && (
                  <div className="grid grid-cols-1 sm:grid-cols-2 gap-2.5 max-h-72 overflow-y-auto pr-1">
                    {data.achievements.map((ach) => (
                      <div
                        key={ach.id}
                        className="flex items-center gap-3 p-2.5 rounded-xl bg-slate-950/75 border border-white/8"
                      >
                        {ach.badge_url ? (
                          <img
                            src={ach.badge_url}
                            alt={ach.title}
                            loading="lazy"
                            className="w-11 h-11 rounded-lg border border-amber-500/30 shrink-0"
                          />
                        ) : (
                          <div className="w-11 h-11 rounded-lg bg-amber-500/10 flex items-center justify-center shrink-0">
                            <Trophy className="w-5 h-5 text-amber-400" />
                          </div>
                        )}
                        <div className="min-w-0 flex-1">
                          <div className="flex items-center justify-between gap-2">
                            <span className="text-xs font-semibold text-white truncate">
                              {ach.title}
                            </span>
                            <span className="text-[10px] font-bold text-amber-400 shrink-0">
                              {ach.points} pts
                            </span>
                          </div>
                          <p className="text-[11px] text-slate-400 line-clamp-2 mt-0.5">
                            {ach.description}
                          </p>
                        </div>
                      </div>
                    ))}
                  </div>
                )}
              </div>
            </div>
          </>
        )}

        {/* Delete Confirmation Popup */}
        {showDeleteConfirm && data && (
          <div
            className="fixed inset-0 z-60 flex items-center justify-center p-4 bg-black/75 backdrop-blur-sm"
            onClick={() => !deleting && setShowDeleteConfirm(false)}
          >
            <div
              className="w-full max-w-md glass-card rounded-2xl p-6 border border-rose-500/35 shadow-2xl space-y-4"
              onClick={(e) => e.stopPropagation()}
            >
              <div className="flex items-start gap-3">
                <div className="w-11 h-11 rounded-xl bg-rose-500/15 border border-rose-500/30 flex items-center justify-center shrink-0">
                  <AlertTriangle className="w-5 h-5 text-rose-400" />
                </div>
                <div>
                  <h3 className="text-lg font-bold text-white">Supprimer cette ROM ?</h3>
                  <p className="text-xs text-slate-400 mt-1">
                    Cette action est irréversible. Le fichier sera définitivement supprimé du disque ainsi que sa fiche dans RomVault.
                  </p>
                </div>
              </div>

              <div className="p-3 rounded-xl bg-slate-950/80 border border-white/10 space-y-1">
                <div className="text-sm font-semibold text-white truncate">{data.game.title}</div>
                <div className="text-[11px] font-mono text-slate-400 break-all">
                  {data.game.file_path}
                </div>
                <div className="text-[11px] text-slate-500">
                  Taille : {formatBytes(data.game.file_size)}
                </div>
              </div>

              <div className="flex items-center justify-end gap-2.5 pt-2">
                <button
                  type="button"
                  disabled={deleting}
                  onClick={() => setShowDeleteConfirm(false)}
                  className="px-4 py-2 rounded-xl bg-white/5 hover:bg-white/10 border border-white/10 text-slate-200 text-sm font-medium transition cursor-pointer disabled:opacity-50"
                >
                  Annuler
                </button>
                <button
                  type="button"
                  disabled={deleting}
                  onClick={handleConfirmDelete}
                  className="px-4 py-2 rounded-xl bg-rose-600 hover:bg-rose-500 text-white text-sm font-semibold flex items-center gap-2 shadow-lg shadow-rose-600/25 transition cursor-pointer disabled:opacity-50"
                >
                  {deleting ? (
                    <Loader2 className="w-4 h-4 animate-spin" />
                  ) : (
                    <Trash2 className="w-4 h-4" />
                  )}
                  {deleting ? 'Suppression...' : 'Supprimer définitivement'}
                </button>
              </div>
            </div>
          </div>
        )}
      </div>
    </div>
  );
};

const InfoRow: React.FC<{ icon: React.ReactNode; label: string; value: string }> = ({
  icon,
  label,
  value,
}) => (
  <div className="flex items-center justify-between gap-2">
    <span className="text-slate-400 flex items-center gap-1.5 text-xs">
      {icon}
      {label}
    </span>
    <span className="text-slate-200 font-medium text-xs text-right truncate max-w-[60%]">
      {value}
    </span>
  </div>
);

const EditInput: React.FC<{
  label: string;
  value: string;
  onChange: (v: string) => void;
  placeholder?: string;
}> = ({ label, value, onChange, placeholder }) => (
  <div>
    <label className="block text-[11px] font-semibold uppercase tracking-wider text-slate-400 mb-1">
      {label}
    </label>
    <input
      type="text"
      value={value}
      onChange={(e) => onChange(e.target.value)}
      placeholder={placeholder}
      className="w-full px-3 py-2 rounded-xl bg-slate-900 border border-white/10 text-sm text-white placeholder-slate-600 focus:outline-none focus:border-violet-500"
    />
  </div>
);
