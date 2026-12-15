// The feedback's body (js/feedback.js) and its replay (scripts/replay-feedback.js)
import assert from 'node:assert/strict';
import fs from 'node:fs';
import os from 'node:os';
import path from 'node:path';
import vm from 'node:vm';
import { createRequire } from 'node:module';
import { test } from 'node:test';
import { feedbackOf, feedbackState, sentSummary, stateSummary } from '../../js/feedback.js';
import { feedbackErrorMessage } from '../../js/api.js';

const require = createRequire(import.meta.url);
const { readFeedback, replayClock, replayScript, toulouseEpoch, printable } = require('../../scripts/replay-feedback.js');
const fixture = require('../../scripts/fixtures/rendez-vous.json');
const ANSWER = JSON.parse(fixture.answers['/v1/toulouse/proposals'].text);
const PLACE = JSON.parse(fixture.answers['/v1/toulouse/place'].text);

const participants = [{ lat: 43.6, lon: 1.44, modes: ['walk'], people: 1 }, { lat: 43.55, lon: 1.47, modes: [], people: 3 }];
const question = { meetingTime: '2026-11-08T12:30', placeType: 'restaurant', participants };

test('feedbackOf: the state only with consent, empty fields left out', () => {
    const state = { participants };
    assert.deepEqual(feedbackOf({ rating: null, comment: '  ', phone: false, consent: true, state: null }), { phone: false });
    assert.deepEqual(feedbackOf({ rating: 5, comment: ' bien ', phone: true, consent: false, state }), { phone: true, rating: 5, comment: 'bien' });
    assert.deepEqual(feedbackOf({ rating: null, comment: 'x', phone: false, consent: true, state }), { phone: false, comment: 'x', state });
});

test('feedbackState: nothing, the form, or the result shown', () => {
    assert.equal(feedbackState({ participants: [], placeType: 'bar', meetingTime: '2026-12-09T19:00', shown: null }), null);
    assert.deepEqual(feedbackState({ participants, placeType: 'bar', meetingTime: '2026-12-09T19:00', shown: null }),
        { meetingTime: '2026-12-09T19:00', placeType: 'bar', participants });
    // With a result, the question as asked (the form may say something else only once the result is cleared)
    const shown = { question, answer: ANSWER, placeAnswers: [PLACE], selected: 1 };
    assert.deepEqual(feedbackState({ participants: [], placeType: 'bar', meetingTime: 'x', shown }),
        { ...question, answer: ANSWER, places: [PLACE], selected: 1 });
    // The city, by its id, in both cases
    const city = { id: 'lyon', name: 'Lyon' };
    assert.equal(feedbackState({ city, participants, placeType: 'bar', meetingTime: 'x', shown: null }).city, 'lyon');
    assert.equal(feedbackState({ city, participants, placeType: 'bar', meetingTime: 'x', shown }).city, 'lyon');
});

test('stateSummary: what is joined, in words, with the names of the result', () => {
    const lines = stateSummary({ ...question, answer: ANSWER, places: [], selected: ANSWER.places.length });
    assert.match(lines[0], /^La position de 2 participants/);
    assert.match(lines[1], /restaurants.*12:30/);
    assert.ok(lines[2].includes(ANSWER.proposals.map(j => ANSWER.places[j].name).join(', ')));
    assert.equal(lines[3], `Le lieu choisi : ${ANSWER.zones.flatMap(z => z.others)[0].name}.`);
    assert.equal(stateSummary({ ...question, participants: participants.slice(0, 1) })[0].startsWith('La position de 1 participant sur'), true);
    assert.equal(stateSummary({ ...question, answer: { ...ANSWER, proposals: [] }, selected: null })[2], 'Le résultat affiché : aucun lieu atteignable par tous.');
});

test('sentSummary: the state\'s details only when the box is ticked', () => {
    const state = { ...question, answer: ANSWER, places: [], selected: 0 };
    assert.deepEqual(sentSummary(null, false), ['Votre note et votre commentaire, et le type d\'écran (téléphone ou ordinateur).']);
    assert.deepEqual(sentSummary(state, false).slice(1), ['Ni les positions ni le résultat : la case n\'est pas cochée.']);
    assert.deepEqual(sentSummary(state, true).slice(1), stateSummary(state));
});

test('feedbackErrorMessage: the feedback\'s own words', () => {
    assert.equal(feedbackErrorMessage({ error: 'rate_limited', retryAfter: 30 }), 'Beaucoup d\'avis d\'affilée : réessayez dans 30 s.');
    assert.match(feedbackErrorMessage({ error: 'body_too_large' }), /sans lui/);
    assert.match(feedbackErrorMessage({}), /L'envoi a échoué/);
});

test('toulouseEpoch: Toulouse time, winter and summer', () => {
    assert.equal(new Date(toulouseEpoch('2026-11-08T12:30')).toISOString(), '2026-11-08T11:30:00.000Z');
    assert.equal(new Date(toulouseEpoch('2026-07-14T22:00')).toISOString(), '2026-07-14T20:00:00.000Z');
});

test('replayClock: when the result was shown, at the latest the meeting time; none without a result', () => {
    const meeting = toulouseEpoch('2026-11-08T12:30');
    const at = ms => new Date(ms).toISOString();
    assert.equal(replayClock({ received: at(meeting - 3600000), state: { ...question, answer: ANSWER } }), meeting - 3600000);
    assert.equal(replayClock({ received: at(meeting + 86400000), state: { ...question, answer: ANSWER } }), meeting);
    assert.equal(replayClock({ received: at(meeting), state: question }), null);
});

test('printable: a stranger\'s text cannot drive the terminal', () => {
    assert.equal(printable('a\u001b[2Jb‮c\nd'), 'a�[2Jb�c�d');
    assert.equal(printable('a\nb\u0007', true), 'a\nb�');
});

test('readFeedback: refuses what the API does not write', () => {
    const dir = fs.mkdtempSync(path.join(os.tmpdir(), 'feedback-'));
    const write = (name, value) => {
        const file = path.join(dir, name);
        fs.writeFileSync(file, JSON.stringify(value));
        return file;
    };
    const good = { received: '2026-11-08T11:00:00Z', comment: 'x', phone: false, state: { ...question, answer: ANSWER } };
    assert.deepEqual(readFeedback(write('good.json', good)), good);
    assert.throws(() => readFeedback(write('a.json', { ...good, received: 'hier' })), /received/);
    assert.throws(() => readFeedback(write('b.json', { ...good, state: { participants: [{ lat: '43', lon: 1, modes: [], people: 1 }] } })), /participants/);
    assert.throws(() => readFeedback(write('c.json', { ...good, state: { ...question, meetingTime: '19h' } })), /meetingTime/);
    assert.throws(() => readFeedback(write('d.json', { ...good, state: { ...question, city: '../x' } })), /city/);
    fs.rmSync(dir, { recursive: true });
});

test('replayScript: the page gets the state, the clock set back and the answers carried', async () => {
    const received = toulouseEpoch('2026-11-08T12:00');
    const script = replayScript({ received: new Date(received).toISOString(), comment: '', phone: false,
        state: { city: 'lyon', ...question, answer: ANSWER, places: [PLACE], selected: 0 } });
    const calls = [];
    const window = { fetch: async url => { calls.push(url); return 'real'; } };
    const context = vm.createContext({ window, location: { href: 'http://localhost:3001/', origin: 'http://localhost:3001' },
        URL, Response, Date, console: { info() {} }, JSON });
    vm.runInContext(script, context);
    assert.deepEqual(JSON.parse(JSON.stringify(window.__rendezVousReplay.participants)), participants); // from another realm
    assert.ok(Math.abs(window.Date.now() - received) < 5000);
    const { cities } = await (await window.fetch('/v1/cities')).json();
    assert.deepEqual(cities.map(({ id, name, center }) => [id, name, center]), [['lyon', 'Lyon', { lat: 43.6, lon: 1.44 }]]);
    assert.deepEqual(await (await window.fetch('/v1/toulouse/proposals', { method: 'POST', body: '{}' })).json(), ANSWER);
    assert.deepEqual(await (await window.fetch('/v1/toulouse/place', { method: 'POST', body: JSON.stringify({ place: PLACE.place.id }) })).json(), PLACE);
    assert.equal((await window.fetch('/v1/toulouse/place', { method: 'POST', body: '{"place":"node/0"}' })).status, 503);
    assert.equal((await window.fetch('/v1/feedback', { method: 'POST', body: '{}' })).status, 200);
    assert.equal(await window.fetch('https://data.geopf.fr/x'), 'real');
    assert.deepEqual(calls, ['https://data.geopf.fr/x']);
    assert.throws(() => replayScript({ received: '2026-11-08T11:00:00Z', comment: 'x', phone: false }), /no state/);
});
