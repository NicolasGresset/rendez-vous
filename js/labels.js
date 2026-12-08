// labels.js - French labels, colors, the duration format and HTML escaping shared by the page's modules

export const MODE_LABELS = { walk: 'marche', bike: 'vélo', car: 'voiture', transit: 'bus/métro' };
// One color per participant (marker and path), none reused for candidates or the chosen place; white text on each
// at 4.5:1 at least (WCAG AA): the number in its disc
export const PARTICIPANT_COLORS = ['#2563EB', '#9333EA', '#0F766E', '#DB2777', '#4D7C0F', '#B91C1C', '#A16207', '#0369A1', '#6D28D9', '#475569'];

// 7 min, 1 h 05
export function formatDuration(seconds) {
    const minutes = Math.round(seconds / 60);
    return minutes < 60 ? `${minutes} min` : `${Math.floor(minutes / 60)} h ${String(minutes % 60).padStart(2, '0')}`;
}

export const escapeHtml = str => String(str).replace(/[&<>"']/g, c => ({
    '&': '&amp;', '<': '&lt;', '>': '&gt;', '"': '&quot;', "'": '&#39;',
}[c]));
