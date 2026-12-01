import React, { useId, useMemo } from 'react';
import { Activity, Clock, Gauge, Timer, TrendingUp } from 'lucide-react';
import { formatBytes } from '../api';

export interface SpeedSample {
  /** Elapsed seconds since upload batch started */
  t: number;
  /** Smoothed upload speed in bytes per second */
  bps: number;
}

export interface UploadTelemetrySnapshot {
  samples: SpeedSample[];
  currentBps: number;
  averageBps: number;
  peakBps: number;
  elapsedSec: number;
  etaSec: number | null;
  transferredBytes: number;
  totalBytes: number;
  completedSession: boolean;
}

interface Props {
  telemetry: UploadTelemetrySnapshot;
  active: boolean;
}

export function formatSpeed(bps: number): string {
  if (!Number.isFinite(bps) || bps <= 0) return '0 o/s';
  const units = ['o/s', 'Ko/s', 'Mo/s', 'Go/s'];
  const idx = Math.min(Math.floor(Math.log(bps) / Math.log(1024)), units.length - 1);
  const value = bps / Math.pow(1024, idx);
  const decimals = idx === 0 ? 0 : value >= 100 ? 0 : 1;
  return `${value.toFixed(decimals).replace('.', ',')} ${units[idx]}`;
}

export function formatDurationShort(secs: number | null | undefined): string {
  if (secs == null || !Number.isFinite(secs) || secs < 0) return '—';
  const rounded = Math.max(0, Math.round(secs));
  if (rounded < 60) return `${rounded} s`;
  const m = Math.floor(rounded / 60);
  const s = rounded % 60;
  if (m >= 60) {
    const h = Math.floor(m / 60);
    const remM = m % 60;
    return `${h} h ${remM.toString().padStart(2, '0')} min`;
  }
  return `${m} min ${s.toString().padStart(2, '0')} s`;
}

function computeNiceMax(maxBps: number): number {
  if (maxBps <= 0) return 10 * 1024 * 1024; // 10 Mo/s default scale
  const padded = maxBps * 1.18;
  // Choose a nice scale in binary units (Ko/s or Mo/s)
  const unit =
    padded >= 1024 * 1024 * 1024
      ? 1024 * 1024 * 1024
      : padded >= 1024 * 1024
      ? 1024 * 1024
      : padded >= 1024
      ? 1024
      : 1;
  const scaled = padded / unit;
  const steps = [1, 2, 5, 10, 15, 20, 25, 30, 40, 50, 75, 100, 150, 200, 250, 500, 1000];
  const nice = steps.find((s) => s >= scaled) ?? Math.ceil(scaled / 100) * 100;
  return nice * unit;
}

interface Point {
  x: number;
  y: number;
}

/**
 * Builds a smooth cubic Bézier path clamped within [yMin, yMax] so the curve never
 * overshoots below the baseline or outside the chart frame.
 */
function buildSmoothLinePath(points: Point[], yMin: number, yMax: number): string {
  if (points.length === 0) return '';
  if (points.length === 1) {
    return `M ${points[0].x.toFixed(1)} ${points[0].y.toFixed(1)}`;
  }

  const clampY = (val: number) => Math.max(yMin, Math.min(yMax, val));
  let d = `M ${points[0].x.toFixed(1)} ${points[0].y.toFixed(1)}`;

  for (let i = 0; i < points.length - 1; i++) {
    const p0 = points[Math.max(0, i - 1)];
    const p1 = points[i];
    const p2 = points[i + 1];
    const p3 = points[Math.min(points.length - 1, i + 2)];

    const cp1x = p1.x + (p2.x - p0.x) / 6;
    const cp1y = clampY(p1.y + (p2.y - p0.y) / 6);
    const cp2x = p2.x - (p3.x - p1.x) / 6;
    const cp2y = clampY(p2.y - (p3.y - p1.y) / 6);

    d += ` C ${cp1x.toFixed(1)} ${cp1y.toFixed(1)}, ${cp2x.toFixed(1)} ${cp2y.toFixed(1)}, ${p2.x.toFixed(1)} ${p2.y.toFixed(1)}`;
  }
  return d;
}

export const UploadSpeedChart: React.FC<Props> = ({ telemetry, active }) => {
  const uid = useId().replace(/:/g, '');
  const hasData = telemetry.samples.length > 0 && (active || telemetry.completedSession);

  const chart = useMemo(() => {
    const width = 440;
    const height = 136;
    const padLeft = 8;
    const padRight = 56;
    const padTop = 14;
    const padBottom = 20;
    const plotW = width - padLeft - padRight;
    const plotH = height - padTop - padBottom;
    const baselineY = padTop + plotH;

    const samples = telemetry.samples;
    const maxSampleBps = samples.reduce((m, s) => Math.max(m, s.bps), telemetry.peakBps);
    const yMax = computeNiceMax(maxSampleBps);

    const tMin = samples.length > 0 ? samples[0].t : 0;
    const tMax = samples.length > 0 ? Math.max(samples[samples.length - 1].t, tMin + 1) : 1;

    const points: Point[] = samples.map((s, idx) => {
      const ratioX =
        samples.length === 1 ? 1 : (s.t - tMin) / Math.max(tMax - tMin, 0.001);
      const x = padLeft + (samples.length === 1 ? idx : ratioX) * plotW;
      const ratioY = Math.max(0, Math.min(1, s.bps / Math.max(yMax, 1)));
      const y = baselineY - ratioY * plotH;
      return { x, y };
    });

    const linePath = buildSmoothLinePath(points, padTop, baselineY);
    const areaPath =
      points.length >= 2
        ? `${linePath} L ${points[points.length - 1].x.toFixed(1)} ${baselineY.toFixed(1)} L ${points[0].x.toFixed(1)} ${baselineY.toFixed(1)} Z`
        : '';

    const peakY =
      telemetry.peakBps > 0
        ? baselineY - Math.max(0, Math.min(1, telemetry.peakBps / Math.max(yMax, 1))) * plotH
        : null;

    const avgY =
      telemetry.averageBps > 0
        ? baselineY - Math.max(0, Math.min(1, telemetry.averageBps / Math.max(yMax, 1))) * plotH
        : null;

    const gridLevels = [0, 0.33, 0.66, 1].map((frac) => ({
      y: baselineY - frac * plotH,
      label: frac === 0 ? '0' : formatSpeed(yMax * frac),
    }));

    const lastPoint = points.length > 0 ? points[points.length - 1] : null;

    return {
      width,
      height,
      padLeft,
      padRight,
      padTop,
      plotW,
      baselineY,
      yMax,
      tMax,
      points,
      linePath,
      areaPath,
      peakY,
      avgY,
      gridLevels,
      lastPoint,
    };
  }, [telemetry.samples, telemetry.peakBps, telemetry.averageBps]);

  return (
    <div className="rounded-2xl bg-slate-950/75 border border-white/10 p-3.5 space-y-3">
      {/* Header + Live/Last Session indicator */}
      <div className="flex flex-wrap items-center justify-between gap-2">
        <div className="flex items-center gap-2">
          <div
            className={`w-7 h-7 rounded-lg flex items-center justify-center border ${
              active
                ? 'bg-cyan-500/15 border-cyan-400/35 text-cyan-300'
                : 'bg-white/5 border-white/10 text-slate-400'
            }`}
          >
            <Activity className="w-4 h-4" />
          </div>
          <div>
            <div className="text-xs font-bold text-white flex items-center gap-2">
              Débit d’envoi temps réel
              {active ? (
                <span className="inline-flex items-center gap-1 px-1.5 py-0.5 rounded-full bg-emerald-500/15 border border-emerald-400/30 text-[10px] font-semibold text-emerald-300">
                  <span className="w-1.5 h-1.5 rounded-full bg-emerald-400 animate-pulse" />
                  Actif
                </span>
              ) : telemetry.completedSession ? (
                <span className="px-1.5 py-0.5 rounded-full bg-violet-500/15 border border-violet-400/30 text-[10px] font-semibold text-violet-300">
                  Dernier lot
                </span>
              ) : (
                <span className="px-1.5 py-0.5 rounded-full bg-white/5 border border-white/10 text-[10px] font-medium text-slate-400">
                  En veille
                </span>
              )}
            </div>
            <div className="text-[11px] text-slate-400 font-mono">
              {hasData
                ? `${formatBytes(telemetry.transferredBytes)} / ${formatBytes(telemetry.totalBytes)}`
                : 'Échantillonnage temps réel (blocs 32 Mo)'}
            </div>
          </div>
        </div>

        {/* Big Instant Speed Readout */}
        <div className="text-right">
          <div
            className={`text-lg font-display font-bold leading-none ${
              active
                ? 'text-transparent bg-clip-text bg-gradient-to-r from-cyan-300 via-violet-300 to-emerald-300'
                : hasData
                ? 'text-slate-200'
                : 'text-slate-600'
            }`}
          >
            {active
              ? formatSpeed(telemetry.currentBps)
              : hasData
              ? formatSpeed(telemetry.averageBps)
              : '0,0 Mo/s'}
          </div>
          <div className="text-[10px] uppercase tracking-wider text-slate-500 mt-0.5">
            {active ? 'Vitesse actuelle' : hasData ? 'Vitesse moyenne' : 'Débit'}
          </div>
        </div>
      </div>

      {/* SVG Speed Curve */}
      <div className="relative rounded-xl bg-[#070b15]/90 border border-white/8 px-2 pt-1 pb-1 overflow-hidden">
        <svg
          viewBox={`0 0 ${chart.width} ${chart.height}`}
          className="w-full h-32 block select-none"
          role="img"
          aria-label="Graphique de vitesse d'upload en temps réel"
        >
          <defs>
            <linearGradient id={`line-grad-${uid}`} x1="0%" y1="0%" x2="100%" y2="0%">
              <stop offset="0%" stopColor="#8b5cf6" />
              <stop offset="55%" stopColor="#22d3ee" />
              <stop offset="100%" stopColor="#34d399" />
            </linearGradient>
            <linearGradient id={`area-grad-${uid}`} x1="0%" y1="0%" x2="0%" y2="100%">
              <stop offset="0%" stopColor="#22d3ee" stopOpacity="0.34" />
              <stop offset="55%" stopColor="#8b5cf6" stopOpacity="0.14" />
              <stop offset="100%" stopColor="#8b5cf6" stopOpacity="0.01" />
            </linearGradient>
            <filter id={`glow-${uid}`} x="-20%" y="-20%" width="140%" height="140%">
              <feGaussianBlur stdDeviation="2.2" result="blur" />
              <feMerge>
                <feMergeNode in="blur" />
                <feMergeNode in="SourceGraphic" />
              </feMerge>
            </filter>
          </defs>

          {/* Horizontal Grid + Right Y-Axis Labels */}
          {chart.gridLevels.map((g, i) => (
            <g key={i}>
              <line
                x1={chart.padLeft}
                y1={g.y}
                x2={chart.padLeft + chart.plotW}
                y2={g.y}
                stroke={i === 0 ? 'rgba(148,163,184,0.22)' : 'rgba(148,163,184,0.09)'}
                strokeDasharray={i === 0 ? undefined : '3 4'}
                strokeWidth="1"
              />
              <text
                x={chart.padLeft + chart.plotW + 6}
                y={g.y + 3}
                fill="rgba(148,163,184,0.65)"
                fontSize="8.5"
                fontFamily="JetBrains Mono, monospace"
              >
                {g.label}
              </text>
            </g>
          ))}

          {/* Peak dashed reference line */}
          {hasData && chart.peakY !== null && telemetry.peakBps > 0 && (
            <g>
              <line
                x1={chart.padLeft}
                y1={chart.peakY}
                x2={chart.padLeft + chart.plotW}
                y2={chart.peakY}
                stroke="rgba(52,211,153,0.4)"
                strokeDasharray="4 4"
                strokeWidth="1"
              />
              <text
                x={chart.padLeft + 4}
                y={Math.max(chart.padTop + 8, chart.peakY - 3)}
                fill="rgba(110,231,183,0.85)"
                fontSize="8"
                fontFamily="JetBrains Mono, monospace"
              >
                Pic {formatSpeed(telemetry.peakBps)}
              </text>
            </g>
          )}

          {/* Average dashed reference line */}
          {hasData &&
            chart.avgY !== null &&
            telemetry.averageBps > 0 &&
            (chart.peakY === null || Math.abs(chart.avgY - chart.peakY) > 12) && (
              <line
                x1={chart.padLeft}
                y1={chart.avgY}
                x2={chart.padLeft + chart.plotW}
                y2={chart.avgY}
                stroke="rgba(167,139,250,0.38)"
                strokeDasharray="2 4"
                strokeWidth="1"
              />
            )}

          {hasData ? (
            <>
              {/* Filled area under speed curve */}
              {chart.areaPath && (
                <path d={chart.areaPath} fill={`url(#area-grad-${uid})`} />
              )}

              {/* Smooth speed stroke */}
              {chart.linePath && (
                <path
                  d={chart.linePath}
                  fill="none"
                  stroke={`url(#line-grad-${uid})`}
                  strokeWidth="2.4"
                  strokeLinecap="round"
                  strokeLinejoin="round"
                  filter={`url(#glow-${uid})`}
                />
              )}

              {/* Active pulsing tip point */}
              {chart.lastPoint && (
                <g>
                  {active && (
                    <circle
                      cx={chart.lastPoint.x}
                      cy={chart.lastPoint.y}
                      r="5.5"
                      fill="rgba(52,211,153,0.35)"
                      className="speed-dot-pulse"
                    />
                  )}
                  <circle
                    cx={chart.lastPoint.x}
                    cy={chart.lastPoint.y}
                    r="3.5"
                    fill={active ? '#34d399' : '#a78bfa'}
                    stroke="#070b15"
                    strokeWidth="1.5"
                  />
                </g>
              )}

              {/* X-axis timeline start / end labels */}
              <text
                x={chart.padLeft}
                y={chart.height - 4}
                fill="rgba(148,163,184,0.55)"
                fontSize="8"
                fontFamily="JetBrains Mono, monospace"
              >
                0 s
              </text>
              <text
                x={chart.padLeft + chart.plotW}
                y={chart.height - 4}
                textAnchor="end"
                fill="rgba(148,163,184,0.55)"
                fontSize="8"
                fontFamily="JetBrains Mono, monospace"
              >
                {formatDurationShort(chart.tMax)}
              </text>
            </>
          ) : (
            /* Idle State Baseline */
            <g>
              <line
                x1={chart.padLeft}
                y1={chart.baselineY - 1}
                x2={chart.padLeft + chart.plotW}
                y2={chart.baselineY - 1}
                stroke="rgba(139,92,246,0.35)"
                strokeWidth="1.5"
                strokeDasharray="6 6"
              />
              <text
                x={chart.padLeft + chart.plotW / 2}
                y={chart.padTop + (chart.baselineY - chart.padTop) / 2 + 2}
                textAnchor="middle"
                fill="rgba(148,163,184,0.55)"
                fontSize="10"
                fontFamily="Inter, sans-serif"
              >
                Déposez des fichiers pour suivre la courbe de débit
              </text>
            </g>
          )}
        </svg>
      </div>

      {/* Telemetry Metrics Strip */}
      <div className="grid grid-cols-2 sm:grid-cols-4 gap-2">
        <MetricPill
          icon={<Gauge className="w-3.5 h-3.5 text-violet-400" />}
          label="Moyenne"
          value={hasData ? formatSpeed(telemetry.averageBps) : '—'}
        />
        <MetricPill
          icon={<TrendingUp className="w-3.5 h-3.5 text-emerald-400" />}
          label="Pic"
          value={hasData ? formatSpeed(telemetry.peakBps) : '—'}
        />
        <MetricPill
          icon={<Timer className="w-3.5 h-3.5 text-cyan-400" />}
          label="Restant (ETA)"
          value={active ? formatDurationShort(telemetry.etaSec) : telemetry.completedSession ? '0 s' : '—'}
        />
        <MetricPill
          icon={<Clock className="w-3.5 h-3.5 text-slate-400" />}
          label="Écoulé"
          value={hasData ? formatDurationShort(telemetry.elapsedSec) : '—'}
        />
      </div>
    </div>
  );
};

const MetricPill: React.FC<{
  icon: React.ReactNode;
  label: string;
  value: string;
}> = ({ icon, label, value }) => (
  <div className="rounded-xl bg-white/[0.025] border border-white/8 px-2.5 py-2">
    <div className="flex items-center gap-1 text-[10px] text-slate-400">
      {icon}
      <span className="truncate">{label}</span>
    </div>
    <div className="text-xs font-mono font-bold text-slate-100 mt-0.5 truncate">{value}</div>
  </div>
);
