// main.js - Meeting point finder: the form's submission, the service's answer, the results and the glue between the
// page's modules. The computation is on the server (docs/architecture.md).

import { askPlace, askPlaces, askProposals, ApiError, UNAVAILABLE, warmUp } from './api.js';
import { loadCity, showCity } from './city.js';
import { placeOf, questionOf, resultOf } from './answer.js';
import { slotPicker } from './slots.js';
import { centerOn, createMap, drawCandidates, showTiles, drawRoute as drawPath } from './map.js';
import { resultsHtml, choiceText, placeLinks, shareText, inSameZone } from './results.js';
import { escapeHtml } from './labels.js';
import { beginBatch, cancelBatch } from './cancel.js';
import { createParticipants } from './participants.js';
import { createSteps, PHONE, FORM_STEPS } from './steps.js';
import { createFeedback, feedbackState } from './feedback.js';

(function () {
    const form = document.getElementById('location-form');
    if (!form || !window.L) return;

    const MAX_PARTICIPANTS = 10;
    // Modes checked for every new participant
    const defaultModes = () => ['walk', 'transit'];

    const status  = document.getElementById('location-status');
    const results = document.getElementById('location-results');
    // Phones: the first screen's own status line, under its button (the other is on the second screen)
    const statuses = [status, document.getElementById('participants-status')];

    // Bring a section into view (below the fixed navigation, see scroll-margin-top in the CSS)
    function scrollToSection(el) {
        const reduced = window.matchMedia('(prefers-reduced-motion: reduce)').matches;
        el.scrollIntoView({ behavior: reduced ? 'auto' : 'smooth', block: 'start' });
    }

    function setStatus(text) {
        statuses.forEach(line => {
            line.textContent = text || '';
            line.hidden = !text;
        });
    }

    const slotValue = slotPicker(document.getElementById('slot'), document.getElementById('slot-options'));

    // Computers (mouse or touchpad): keyboard flow between the fields, draggable participant points
    const finePointer = window.matchMedia('(pointer: fine)').matches;

    const map = createMap('location-map');
    const resultLayer = L.layerGroup().addTo(map);
    let routeLayers = [];    // per participant: layer group holding its path to the selected place
    // Displayed result: { data (answer.js resultOf), question, rows, selected (candidate index), wanted, and the answers as
    // received, for the feedback: answer (the proposals'), placeAnswers (the places asked since) }
    let current = null;

    // Any change to the participants or the place type makes the displayed result stale, and the message
    // about the former question too (not the one saying the service does not answer)
    function clearResults() {
        cancelBatch(); // what still runs for this result is no longer wanted
        if (status.textContent !== UNAVAILABLE) setStatus('');
        resultLayer.clearLayers();
        routeLayers = [];
        current = null;
        participantForm.unbindPopups();
        results.hidden = true;
    }

    // ---- The city: asked as the page opens; after a failure, again at the first use of the form ----
    let city = null;
    let cityPromise = null;
    const getCity = () => {
        cityPromise = cityPromise || loadCity().then(found => {
            city = found.city;
            showCity(city, found.cities);
            slotValue.setTimeZone(city.timezone);
            // Someone may already be placed, where they are, if the service was slow to answer
            if (!participantForm.snapshot().length) centerOn(map, city);
            return city;
        }, err => {
            cityPromise = null;
            throw err;
        });
        return cityPromise;
    };
    // Without the city, the map shows the whole country
    getCity().catch(err => console.error(err)).then(() => showTiles(map));

    // Its places for the address search and category labels, loaded once per page, as soon as it is shown
    let dataPromise = null;
    let categoryLabels = {};
    const getData = () => {
        dataPromise = dataPromise || getCity().then(askPlaces)
            .then(data => { categoryLabels = data.categories; return data; })
            .catch(err => { dataPromise = null; throw err; });
        return dataPromise;
    };

    const participantForm = createParticipants({ map, finePointer, getCity: () => city, getData, defaultModes, maxParticipants: () => MAX_PARTICIPANTS,
        scrollToSection, setStatus, onStale: () => { clearResults(); updateReady(); } });
    // Phones: two cards, so that the first screen fits without scrolling; more with "+ ajouter un participant"
    participantForm.start(window.matchMedia(PHONE).matches ? 2 : 3);

    // ---- The buttons look ready only when they can be used: two participants placed at least (and the service
    // answering, for the computation). Otherwise they look disabled but stay clickable, to say why ----
    const submit = form.querySelector('[type="submit"]');
    const toMeeting = document.getElementById('to-meeting');
    function updateReady() {
        const blocked = !!participantForm.problem();
        toMeeting.setAttribute('aria-disabled', String(blocked));
        submit.setAttribute('aria-disabled', String(blocked || serverDown));
    }
    form.addEventListener('input', updateReady); // a typed address, not chosen yet, is a problem
    updateReady();

    const stepBack = document.getElementById('step-back');
    const stepCount = document.getElementById('step-count');
    // ---- Phones: one screen at a time (steps.js); the map, hidden until the results, takes its size when shown ----
    const steps = createSteps({
        available: step => step !== 'results' || !!current,
        onShow: step => {
            if (step === 'results') map.invalidateSize();
            stepBack.textContent = step === 'results' ? '← Lieu et horaire' : '← Participants';
            stepBack.hidden = step === 'participants';
            if (FORM_STEPS.includes(step)) stepCount.textContent = `Étape ${FORM_STEPS.indexOf(step) + 1} sur ${FORM_STEPS.length}`;
        },
    });
    // The welcome's button: the form, and the connection opened meanwhile
    document.getElementById('start').addEventListener('click', () => {
        warmUpOnce();
        steps.go('participants');
    });
    toMeeting.addEventListener('click', () => {
        try {
            participantForm.read();
        } catch (err) {
            return setStatus(err.message);
        }
        setStatus('');
        steps.go('meeting');
    });
    // One back button, above the screen: to the participants from place and time, to place and time from the results
    stepBack.addEventListener('click', () => steps.back(steps.current() === 'results' ? 'meeting' : 'participants'));

    // ---- The connection, opened at the first use of the form; a service that does not answer is told at once ----
    // Resolves to whether the service answers; a failure is tried again at the next use
    let warmingUp = null;
    let serverDown = false;
    function warmUpOnce() {
        // Without its city, the page can ask nothing: the same as a service down
        warmingUp = warmingUp || warmUp().then(ok => ok && getCity().then(() => true, () => false)).then(ok => {
            serverDown = !ok;
            if (ok) {
                if (status.textContent === UNAVAILABLE) setStatus('');
            } else {
                warmingUp = null;
                setStatus(UNAVAILABLE);
            }
            updateReady();
            return ok;
        });
        return warmingUp;
    }
    form.addEventListener('focusin', warmUpOnce);
    form.addEventListener('pointerdown', warmUpOnce);
    map.on('click', warmUpOnce);

    // ---- Results (results.js): the chosen place, each participant's trip to it, the paths on the map ----
    function drawSelection(fit) {
        const { data, rows, selected } = current;
        const place = data.candidates[selected];
        resultLayer.clearLayers();
        drawCandidates(resultLayer, data.candidates, categoryLabels, { selected, proposals: data.proposals, onSelect: selectPlace,
            also: place?.zoneInfo ? inSameZone(data, place) : [] });
        routeLayers = data.participants.map((p, i) => {
            participantForm.markerOf(rows[i])
                ?.bindPopup(`<strong>${escapeHtml(p.label)}</strong><br>${choiceText(place?.choices[i])}`);
            return place ? L.layerGroup().addTo(resultLayer) : null;
        });
        if (place) data.participants.forEach((p, i) => drawPath(routeLayers[i], p, place, place.routes[i], p.color));
        if (fit) {
            const shown = data.proposals.map(j => data.candidates[j]);
            const points = [...shown.map(c => [c.lat, c.lon]), ...data.participants.map(p => [p.lat, p.lon])];
            if (points.length) map.fitBounds(points, { padding: [30, 30], maxZoom: 16 });
        }
    }

    // A place of a zone without times: asked now, then shown unless another place was chosen meanwhile
    async function scoreThenSelect(j) {
        const shown = current;
        const { data } = shown;
        shown.wanted = j;
        if (data.candidates[j].computing) return;
        data.candidates[j].computing = true;
        data.candidates[j].failed = false;
        renderResults();
        try {
            const answer = await askPlace(city, shown.question, data.candidates[j].id, beginBatch());
            if (current === shown) shown.placeAnswers.push(answer);
            data.candidates[j] = placeOf(answer, data.candidates[j]);
        } catch (err) {
            if (current !== shown) return; // the result was cleared meanwhile
            if (err.name !== 'ApiError') console.error(err);
            data.candidates[j].computing = false;
            data.candidates[j].failed = true;
        }
        if (current !== shown) return;
        if (shown.wanted === j && data.candidates[j].score != null) return selectPlace(j);
        renderResults();
        drawSelection(false);
    }

    function selectPlace(j) {
        if (current?.data.candidates[j]?.pending) return scoreThenSelect(j);
        if (!current || j === current.selected || current.data.candidates[j]?.score == null) return;
        current.wanted = j;
        current.selected = j;
        renderResults();
        drawSelection(false);
    }

    function renderResults() {
        const othersOpen = results.querySelector('.zone-others')?.open;
        results.innerHTML = resultsHtml(current.data, current.selected, categoryLabels);
        results.querySelectorAll('.proposal, .zone-other').forEach(button =>
            button.addEventListener('click', () => selectPlace(Number(button.dataset.place))));
        if (othersOpen && results.querySelector('.zone-others')) results.querySelector('.zone-others').open = true;
        results.querySelector('#place-share')?.addEventListener('click', sharePlace);
        results.querySelector('#result-feedback').addEventListener('click', feedback.open);
        // A click anywhere on a card folds or unfolds its details; the summary toggles natively,
        // the unfolded details and a text selection are left alone
        results.querySelectorAll('.trip-card').forEach(card => card.addEventListener('click', e => {
            const details = card.querySelector('details');
            if (!details || e.target.closest('summary, a, button')) return;
            if (details.open && details.contains(e.target)) return;
            if (String(window.getSelection())) return;
            details.open = !details.open;
        }));
        results.hidden = false;
    }

    // Phones: the system share sheet (messaging apps); otherwise the text and the OpenStreetMap
    // link are copied, to paste in a message. Nothing goes through this site
    async function sharePlace() {
        const place = current.data.candidates[current.selected];
        const text = shareText(place, current.data.slot);
        const url = placeLinks(place).osm;
        const shareStatus = results.querySelector('#place-share-status');
        try {
            if (navigator.share) return await navigator.share({ title: place.name, text, url });
            await navigator.clipboard.writeText(`${text}\n${url}`);
            shareStatus.textContent = 'Copié : à coller dans un message.';
        } catch (err) {
            if (err.name === 'AbortError') return; // share sheet closed
            console.error(err);
            shareStatus.textContent = 'Partage impossible : utilisez les liens ci-contre.';
        }
    }

    document.getElementById('place-type').addEventListener('change', clearResults);

    // The computation, from the form as it is
    async function compute() {
        if (serverDown && !await warmUpOnce()) return; // told by warmUpOnce; asked again, it may answer now
        let participants;
        try {
            participants = participantForm.read();
        } catch (err) {
            return setStatus(err.message);
        }
        const placeType = form.querySelector('[name="place-type"]:checked').value;
        const rows = participants.map(p => p.row);
        const question = questionOf(participants, placeType, slotValue());

        participantForm.setActive(null); // a click on the result map no longer moves anyone
        clearResults();
        const signal = beginBatch(); // cancelled by clearResults when a participant or the place type changes
        setStatus('Recherche des meilleurs lieux…');
        submit.disabled = true;
        try {
            await getData();
            const answer = await askProposals(city, question, signal);
            if (signal.aborted) return;
            const data = resultOf(answer, participants.map(({ row, ...p }) => p));
            current = { data, question, rows, selected: data.best, answer, placeAnswers: [] };
            setStatus('');
            steps.go('results'); // before drawing: on phones, the map gets its size there
            drawSelection(true);
            renderResults();
            if (!window.matchMedia(PHONE).matches) scrollToSection(results);
        } catch (err) {
            if (err.name === 'AbortError') return setStatus('');
            if (!(err instanceof ApiError)) console.error(err);
            setStatus(err instanceof ApiError ? err.message : UNAVAILABLE);
        } finally {
            submit.disabled = false;
        }
    }
    form.addEventListener('submit', e => {
        e.preventDefault();
        compute();
    });

    // ---- Feedback (feedback.js): from the footer's link, on this page or another (/#avis), and under the results ----
    const feedback = createFeedback({
        dialog: document.getElementById('feedback'),
        phone: () => window.matchMedia(PHONE).matches,
        getState: () => feedbackState({
            city,
            participants: participantForm.snapshot(),
            placeType: form.querySelector('[name="place-type"]:checked').value,
            meetingTime: slotValue(),
            shown: current && { question: current.question, answer: current.answer, placeAnswers: current.placeAnswers, selected: current.selected },
        }),
    });
    document.querySelectorAll('a[href="/#avis"]').forEach(link => link.addEventListener('click', e => {
        e.preventDefault();
        feedback.open();
    }));
    if (window.location.hash === '#avis') {
        window.history.replaceState(window.history.state, '', window.location.pathname + window.location.search);
        feedback.open();
    }

    // ---- Replay of a visitor's feedback, on the developer's machine only (scripts/replay-feedback.js: the dev server
    // sets window.__rendezVousReplay, never set on the site): the form as it was, then the result as it was shown, from
    // the answers it carried, without any call ----
    const replay = window.__rendezVousReplay;
    if (replay) replayState(replay);

    async function replayState(state) {
        await getCity();
        participantForm.replaceWith(state.participants.map((p, i) => ({ ...p, name: `Participant ${i + 1} (rejoué)` })),
            i => state.participants[i].modes);
        const placeType = [...form.querySelectorAll('[name="place-type"]')].find(input => input.value === state.placeType);
        if (placeType) placeType.checked = true;
        if (state.meetingTime && !slotValue.select(state.meetingTime.slice(11))) console.warn('replay: meeting time not offered');
        updateReady();
        if (!state.answer) return;
        steps.go('meeting');
        await compute();
        if (state.selected != null && current) selectPlace(state.selected);
    }
})();
