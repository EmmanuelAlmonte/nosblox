import type { QrMatrix } from '../api/types';
import './zap.css';
// Draws a QR matrix the backend made (verification-and-tips.md 3.10). SVG shapes and
// presentation attributes only: the window's CSP forbids inline styles. The window builds
// no code itself; it only draws the rows it was given.

/** Modules of white on every side, as the QR standard asks, so wallets can find the code. */
export const QUIET_ZONE = 4;

/** One path for every dark module; a run of dark modules in a row is one rectangle. */
export function qrPath(matrix: QrMatrix): string {
    let path = '';
    matrix.rows.forEach((row, y) => {
        for (let x = 0; x < row.length; x++) {
            if (row[x] !== '1') continue;
            let width = 1;
            while (row[x + width] === '1') width++;
            path += `M${x + QUIET_ZONE} ${y + QUIET_ZONE}h${width}v1h-${width}z`;
            x += width - 1;
        }
    });
    return path;
}

/**
 * `label` is the accessible name. `example` stamps the mock's seeded noise so it cannot be
 * mistaken for a code a wallet could read.
 */
export function QrCode({ matrix, label, example = false }: { matrix: QrMatrix; label: string; example?: boolean }) {
    const side = matrix.size + QUIET_ZONE * 2;
    const middle = side / 2;
    return <svg className="qr-code" role="img" aria-label={label} viewBox={`0 0 ${side} ${side}`} shapeRendering="crispEdges">
        <rect width={side} height={side} fill="#fff"/>
        <path d={qrPath(matrix)} fill="#000"/>
        {example && <>
            <rect x={middle - 13} y={middle - 4} width="26" height="8" fill="#fff"/>
            <text x={middle} y={middle + 1.6} fontSize="4.5" fontWeight="700" fontFamily="monospace" textAnchor="middle" fill="#000">EXAMPLE</text>
        </>}
    </svg>;
}
