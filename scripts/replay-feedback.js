// replay-feedback.js - The visitors' feedback (POST /v1/feedback; the files are fetched from the server, see the
// home-server runbook), listed, and replayed in the page as the visitor saw it. Not deployed.
//
//   node scripts/replay-feedback.js list [dir]    every feedback of dir (default FEEDBACK_DIR or ~/rendez-vous-feedback)
//   node scripts/replay-feedback.js show <file>   one feedback in full, then the dev server replaying it: open
//                                                 http://localhost:3002 (PORT to change; 3001 stays free for the
//                                                 usual dev server; Ctrl+C to stop)
//
// The replay: the dev server (REPLAY=<file>) adds /__replay.js to the tool's page, before any of its scripts. The
// participants are placed where they were, with their modes and people, the place type and meeting time chosen; with a
// result, the page's clock is set back to when it was shown and the API's calls get the answers the feedback carried:
// the result is the one the visitor saw, nothing is computed again (the timetables change). Without a result, only
// the form is filled. A feedback sent from the replay is not sent.
//
// The files come from strangers (validated by the API, but read here as untrusted): their shape is checked, their
// text printed without control characters, and the page shows names through escapeHtml as for any answer.

const fs = require('fs');
const os = require('os');
const path = require('path');

const DEFAULT_DIR = process.env.FEEDBACK_DIR || path.join(os.homedir(), 'rendez-vous-feedback');
// Beside the usual dev server (3001), which may be running
const REPLAY_PORT = process.env.PORT || '3002';
const PLACE_TYPES = { station: 'stations', bar: 'bars', cafe: 'cafés', restaurant: 'restaurants' };

// Text from a stranger, safe to print in a terminal: no control characters (escape sequences) nor direction overrides
const printable = (text, keepNewlines = false) => String(text)
    .replace(/[\p{Cc}\u202a-\u202e\u2066-\u2069]/gu, c => (keepNewlines && c === '\n' ? c : '�'));

const isNumber = x => typeof x === 'number' && Number.isFinite(x);

// Reads and checks a feedback file: throws when its shape is not the one the API writes
function readFeedback(file) {
    const f = JSON.parse(fs.readFileSync(file, 'utf8'));
    const fail = what => { throw new Error(`${file}: not a feedback file (${what})`); };
    if (typeof f !== 'object' || f === null || Number.isNaN(Date.parse(f.received))) fail('received');
    if (typeof f.comment !== 'string') fail('comment');
    const s = f.state;
    if (s == null) return f;
    if (!Array.isArray(s.participants) || !s.participants.every(p => isNumber(p.lat) && isNumber(p.lon) && isNumber(p.people)
        && Array.isArray(p.modes) && p.modes.every(m => typeof m === 'string'))) fail('participants');
    if (s.city != null && !/^[a-z0-9-]+$/.test(s.city)) fail('city');
    if (s.meetingTime != null && !/^\d{4}-\d\d-\d\dT\d\d:\d\d$/.test(s.meetingTime)) fail('meetingTime');
    if (s.answer != null && (!Array.isArray(s.answer.places) || !Array.isArray(s.answer.proposals) || !Array.isArray(s.answer.zones))) fail('answer');
    if (s.places != null && !Array.isArray(s.places)) fail('places');
    return f;
}

// "YYYY-MM-DDTHH:MM" in Toulouse -> epoch milliseconds
function toulouseEpoch(local) {
    const [date, time] = local.split('T');
    const [y, mo, d] = date.split('-').map(Number);
    const [h, mi] = time.split(':').map(Number);
    const wanted = Date.UTC(y, mo - 1, d, h, mi);
    const offsetAt = epoch => {
        const parts = Object.fromEntries(new Intl.DateTimeFormat('en-GB', { timeZone: 'Europe/Paris', hourCycle: 'h23',
            year: 'numeric', month: '2-digit', day: '2-digit', hour: '2-digit', minute: '2-digit' })
            .formatToParts(epoch).map(p => [p.type, p.value]));
        return Date.UTC(+parts.year, +parts.month - 1, +parts.day, +parts.hour, +parts.minute) - epoch;
    };
    const guess = wanted - offsetAt(wanted);
    return wanted - offsetAt(guess);
}

// The page's clock during the replay of a result: when it was shown, at the latest at the meeting time (the page offers
// today's meeting times from the quarter hour begun); null without a result (the real clock: the form can be computed
// again for today)
function replayClock(f) {
    if (!f.state?.answer || !f.state.meetingTime) return null;
    return Math.min(Date.parse(f.received), toulouseEpoch(f.state.meetingTime));
}

// Runs in the page before its scripts (serialized into /__replay.js)
function replayPreload(state, now) {
    if (now != null) {
        const RealDate = Date;
        const shift = now - RealDate.now();
        class ReplayDate extends RealDate {
            constructor(...args) { if (args.length) super(...args); else super(RealDate.now() + shift); }
            static now() { return RealDate.now() + shift; }
        }
        window.Date = ReplayDate;
    }
    // The city, as far as showing the answer needs it (the feedback keeps its id only)
    const id = state.city || 'toulouse';
    const everywhere = { minLat: -90, maxLat: 90, minLon: -180, maxLon: 180 };
    const city = { id, name: id[0].toUpperCase() + id.slice(1), timezone: 'Europe/Paris', area: everywhere, startArea: everywhere,
        center: { lat: state.participants[0]?.lat ?? 43.6, lon: state.participants[0]?.lon ?? 1.44 }, credits: [], available: true };
    const realFetch = window.fetch.bind(window);
    const json = (data, status = 200) => new Response(JSON.stringify(data), { status, headers: { 'Content-Type': 'application/json' } });
    window.fetch = async (input, init = {}) => {
        const url = new URL(typeof input === 'string' ? input : input.url, location.href);
        if (url.origin !== location.origin || !url.pathname.startsWith('/v1/')) return realFetch(input, init);
        if (url.pathname === '/v1/feedback') {
            console.info('replay: the feedback is not sent');
            return json({ status: 'ok' });
        }
        if (!state.answer) return realFetch(input, init);
        const route = url.pathname.split('/').pop(); // after the city's id, which changes nothing here
        if (route === 'health') return json({ status: 'ok' });
        if (route === 'cities') return json({ cities: [city] });
        // For its names of categories only: the repository's copy has them all
        if (route === 'places') return realFetch('/data/pois-toulouse.json');
        if (route === 'proposals') return json(state.answer);
        if (route === 'place') {
            const id = JSON.parse(init.body).place;
            const found = (state.places || []).find(p => p.place?.id === id);
            if (!found) console.info('replay: this place was not asked by the visitor');
            return found ? json(found) : json({ error: 'engine_unavailable' }, 503);
        }
        return realFetch(input, init);
    };
    window.__rendezVousReplay = state;
    // Without an answer to show, the form is replayed on the real service, in its city
    if (!state.answer && state.city) window.history.replaceState(null, '', `/${state.city}`);
}

// The content of /__replay.js for a feedback
function replayScript(f) {
    if (!f.state) throw new Error('this feedback carries no state to replay');
    return `(${replayPreload})(${JSON.stringify(f.state)}, ${JSON.stringify(replayClock(f))});\n`;
}

const inToulouse = iso => new Intl.DateTimeFormat('fr-FR', { timeZone: 'Europe/Paris', dateStyle: 'short', timeStyle: 'short' })
    .format(new Date(iso));
const stars = rating => (rating ? '★'.repeat(rating) + '☆'.repeat(5 - rating) : '-----');

function describe(f) {
    const lines = [`Reçu le ${inToulouse(f.received)} · ${stars(f.rating)} · ${f.phone ? 'téléphone' : 'ordinateur'}`];
    lines.push(f.comment ? printable(f.comment, true) : '(pas de commentaire)');
    const s = f.state;
    if (!s) return [...lines, 'Sans état joint.'];
    lines.push(`${s.participants.length} participant(s) : ${s.participants.map(p => `${p.lat.toFixed(4)},${p.lon.toFixed(4)} ${p.modes.join('+') || '(aucun mode)'}${p.people > 1 ? ` ×${p.people}` : ''}`).join(' ; ')}`);
    if (s.city) lines.push(`Ville : ${printable(s.city)}`);
    lines.push(`${PLACE_TYPES[s.placeType] ?? printable(s.placeType ?? '?')} à ${printable(s.meetingTime ?? '?')}`);
    if (s.answer) {
        const { places, proposals } = s.answer;
        lines.push(`Propositions : ${proposals.map(j => printable(places[j]?.name)).join(', ') || 'aucune'}`);
        if (s.selected != null && !proposals.includes(s.selected)) lines.push(`Lieu choisi : candidat ${s.selected}`);
        if (s.places?.length) lines.push(`Autres lieux calculés : ${s.places.map(p => printable(p.place?.name)).join(', ')}`);
        lines.push(`Données : ${printable(JSON.stringify(s.answer.data))}`);
    }
    return lines;
}

function main([command, arg]) {
    if (command === 'list') {
        const dir = arg || DEFAULT_DIR;
        const files = fs.readdirSync(dir).filter(name => name.endsWith('.json') && !name.startsWith('.')).sort();
        for (const name of files) {
            try {
                const f = readFeedback(path.join(dir, name));
                const state = f.state ? `${f.state.participants.length} part.${f.state.answer ? ', résultat' : ''}` : 'sans état';
                const comment = printable(f.comment).slice(0, 70);
                console.log(`${name}  ${inToulouse(f.received)}  ${stars(f.rating)}  ${f.phone ? 'tél' : 'pc '}  ${state.padEnd(18)} ${comment}`);
            } catch (err) {
                console.log(`${name}  ${printable(err.message)}`);
            }
        }
        console.log(`${files.length} avis dans ${dir}`);
    } else if (command === 'show' && arg) {
        const f = readFeedback(arg);
        console.log(describe(f).join('\n'));
        if (!f.state) return;
        console.log(`\nRejeu : http://localhost:${REPLAY_PORT} (Ctrl+C pour arrêter)`);
        const { spawn } = require('child_process');
        spawn(process.execPath, [path.join(__dirname, 'dev-server.js')], { env: { ...process.env, PORT: REPLAY_PORT, REPLAY: path.resolve(arg) }, stdio: 'inherit' });
    } else {
        console.log('usage: node scripts/replay-feedback.js list [dir] | show <file>');
    }
}

if (require.main === module) main(process.argv.slice(2));

module.exports = { readFeedback, replayScript, replayClock, toulouseEpoch, printable };
