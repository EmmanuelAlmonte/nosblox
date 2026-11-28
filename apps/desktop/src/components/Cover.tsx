import { useEffect, useId, useRef, useState } from 'react';
import { gameLookup } from '../api/fixtures';
import type { GameId } from '../api/types';
import './cards.css';
// The procedural palette is used only when a bundled illustration fails.
const palettes: Record<string, string[]> = {
    skyrim: ['#22313a', '#2f414b', '#41545d', '#5b6d73', '#8fa0a0'],
    minecraft: ['#4f8a2b', '#6aab3d', '#7cc354', '#7a4f27', '#5e3c1e', '#8e8e8e'],
    fallout4: ['#2f2e22', '#4d4b30', '#6f6b3f', '#9d8f51', '#c7b268'],
    outerwilds: ['#0d1530', '#17234c', '#24356b', '#e9a23b', '#f4d58d'],
    hl2: ['#24272b', '#33373d', '#474c53', '#e2782a'],
    bo2: ['#1b1f22', '#2b3236', '#3d464c', '#66737a', '#c4492b'],
    ror2: ['#221833', '#3a2856', '#5a3f7d', '#d6a23f'],
    dide: ['#1d2a24', '#2d4237', '#45604f', '#b9a374', '#8a2f2a'],
    gtasa: ['#3a2a1c', '#6a4a2a', '#a87537', '#e0b25c', '#2f5f45'],
    skate3: ['#1c2430', '#2b3a4f', '#45607f', '#e8e3d4'],
};
function GameBadge({ game }: { game: GameId }) {
    const id = useId();
    const [dismissed, setDismissed] = useState(false);
    const info = gameLookup[game];
    return <span className={`gicon game-badge icon-${game}${dismissed ? ' tooltip-dismissed' : ''}`} role="img" tabIndex={0} aria-label={info.name} aria-describedby={id} onFocus={() => setDismissed(false)} onMouseEnter={() => setDismissed(false)} onKeyDown={event => { if (event.key === 'Escape') setDismissed(true); }}>{info.badge}<span id={id} role="tooltip" className="game-tooltip">{info.name}</span></span>;
}
function random(seed: string) { let s = [...seed].reduce((n, c) => (n * 31 + c.charCodeAt(0)) >>> 0, 0); return () => { s = (Math.imul(s, 1664525) + 1013904223) >>> 0; return s / 4294967296; }; }
function paint(ctx: CanvasRenderingContext2D, game: string, seed: string) {
    const pal = palettes[game] ?? palettes.bo2!;
    const r = random(seed);
    ctx.fillStyle = pal[0]!;
    ctx.fillRect(0, 0, 960, 480);
    if (game === 'minecraft') {
        for (let y = 0; y < 480; y += 32)
            for (let x = 0; x < 960; x += 32) {
                ctx.fillStyle = pal[Math.floor(r() * pal.length)]!;
                ctx.fillRect(x, y, 32, 32);
                ctx.fillStyle = 'rgba(0,0,0,.12)';
                ctx.fillRect(x, y + 26, 32, 6);
            }
    }
    else if (game === 'outerwilds' || game === 'ror2') {
        const gradient = ctx.createRadialGradient(720, 350, 0, 640, 260, 640);
        gradient.addColorStop(0, pal[2]!);
        gradient.addColorStop(1, pal[0]!);
        ctx.fillStyle = gradient;
        ctx.fillRect(0, 0, 960, 480);
        for (let i = 0; i < 120; i++) {
            ctx.fillStyle = i % 5 ? '#e6dccb' : pal[3]!;
            ctx.fillRect(r() * 960, r() * 480, 1 + r() * 3, 1 + r() * 3);
        }
        ctx.strokeStyle = pal[3]!;
        ctx.lineWidth = 2;
        ctx.beginPath();
        ctx.ellipse(460, 260, 290, 95, -.4, 0, Math.PI * 2);
        ctx.stroke();
    }
    else if (game === 'skyrim' || game === 'dide') {
        for (let layer = 0; layer < 7; layer++) {
            ctx.fillStyle = pal[layer % pal.length]!;
            ctx.globalAlpha = .5;
            ctx.beginPath();
            ctx.moveTo(0, 480);
            for (let x = 0; x <= 1000; x += 60)
                ctx.lineTo(x, 150 + layer * 35 + r() * 130);
            ctx.lineTo(960, 480);
            ctx.fill();
        }
        ctx.globalAlpha = 1;
    }
    else {
        ctx.strokeStyle = pal[2]!;
        ctx.lineWidth = game === 'hl2' || game === 'skate3' ? 2 : 35;
        for (let x = -480; x < 1300; x += 70) {
            ctx.beginPath();
            ctx.moveTo(x, 0);
            ctx.lineTo(x + 480, 480);
            ctx.stroke();
        }
        for (let i = 0; i < 45; i++) {
            ctx.fillStyle = pal[3]!;
            ctx.globalAlpha = .2;
            ctx.fillRect(r() * 960, r() * 480, 20 + r() * 120, 2);
        }
        ctx.globalAlpha = 1;
    }
}
function CoverArt({ game, side, lazy }: { game: GameId; side: string; lazy: boolean }) {
    const [failed, setFailed] = useState(false);
    const canvas = useRef<HTMLCanvasElement>(null);
    useEffect(() => {
        if (!failed) return;
        const ctx = canvas.current?.getContext('2d');
        if (ctx) paint(ctx, game, game);
    }, [failed, game]);
    return <div className={`cover-art cover-art-${side}`}>{failed
        ? <canvas aria-hidden="true" ref={canvas} width="960" height="480"/>
        : <img src={`/art/${game}.webp`} alt="" loading={lazy ? 'lazy' : 'eager'} width="1920" height="960" onError={() => setFailed(true)}/>}</div>;
}
export function Cover({ games, port = false, lazy = true }: {
    games: GameId[];
    port?: boolean;
    lazy?: boolean;
}) {
    const mashup = games.length > 1;
    return <div className={`cover${mashup ? ' cover-mashup' : ''}`}>
        {games.slice(0, 2).map((game, i) => <CoverArt key={game} game={game} side={i ? 'right' : 'left'} lazy={lazy}/>)}
        {mashup && <div className="cover-seam" aria-hidden="true"/>}
        <div className="cover-shade" aria-hidden="true"/>
        {port && games[0] ? <div aria-hidden="true" className={`port-wordmark port-art-${games[0]}`}><strong>{gameLookup[games[0]!].name.toUpperCase()}</strong><span>RUST PORT</span></div>
            : <div className="cover-names" aria-hidden="true">{games.slice(0, 2).map(game => <span key={game}>{gameLookup[game].name}</span>)}</div>}
        <div className="icons game-badges">{games.map((g, i) => <span className="icon-pair" key={g}>{i > 0 && <span className="plus" aria-hidden="true">+</span>}<GameBadge game={g}/></span>)}</div>
    </div>;
}
const isGameId = (id: string): id is GameId => Object.hasOwn(gameLookup, id);
/** Small row art from the bundled covers; games without art, or failed images, keep the text badge. */
export function Thumbnail({ games, fallback }: { games: string[]; fallback: string }) {
    const [failed, setFailed] = useState(false);
    const art = games.filter(isGameId).slice(0, 2);
    if (art.length === 0 || failed) return <span className="gicon" aria-hidden="true">{fallback}</span>;
    return <span className={`thumb${art.length > 1 ? ' thumb-mashup' : ''}`} aria-hidden="true">{art.map(game => <img key={game} src={`/art/${game}.webp`} alt="" loading="lazy" decoding="async" onError={() => setFailed(true)}/>)}</span>;
}
export function ExampleCode({ seed }: {
    seed: string;
}) {
    const canvas = useRef<HTMLCanvasElement>(null);
    useEffect(() => {
        const ctx = canvas.current?.getContext('2d');
        if (!ctx)
            return;
        const r = random(seed);
        ctx.fillStyle = '#fff';
        ctx.fillRect(0, 0, 148, 148);
        ctx.fillStyle = '#111';
        for (let y = 0; y < 29; y++)
            for (let x = 0; x < 29; x++)
                if (r() > .5)
                    ctx.fillRect(16 + x * 4, 16 + y * 4, 4, 4);
        for (const [x, y] of [[16, 16], [104, 16], [16, 104]]) {
            ctx.fillStyle = '#111';
            ctx.fillRect(x!, y!, 28, 28);
            ctx.fillStyle = '#fff';
            ctx.fillRect(x! + 4, y! + 4, 20, 20);
            ctx.fillStyle = '#111';
            ctx.fillRect(x! + 8, y! + 8, 12, 12);
        }
        ctx.fillStyle = '#fff';
        ctx.fillRect(44, 63, 60, 24);
        ctx.fillStyle = '#111';
        ctx.font = 'bold 12px monospace';
        ctx.textAlign = 'center';
        ctx.fillText('EXAMPLE', 74, 79);
    }, [seed]);
    return <canvas ref={canvas} className="example-code" width="148" height="148" role="img" aria-label="Example code, not a real invoice"/>;
}
