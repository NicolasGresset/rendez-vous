// feedback.js - The visitor's feedback: an optional rating out of 5, a comment and, only when the visitor ticks the box,
// the page's state (positions, place type, meeting time, the answers shown), so that the author can replay it
// (scripts/replay-feedback.js). Sent to the API (POST /v1/feedback), kept 6 months (docs/architecture.md § Feedback).

import { ApiError, sendFeedback } from './api.js';

const PLACE_TYPES = { station: 'stations', bar: 'bars', cafe: 'cafés', restaurant: 'restaurants' };
const plural = (n, word) => `${n} ${word}${n > 1 ? 's' : ''}`;

// The body sent. state: the page's (feedbackState), joined only with consent
export function feedbackOf({ rating, comment, phone, consent, state }) {
    const body = { phone: !!phone };
    if (rating) body.rating = rating;
    if (comment.trim()) body.comment = comment.trim();
    if (consent && state) body.state = state;
    return body;
}

// The page's state: the city (null if not known), the participants placed, the place type and meeting time, and when a result is shown, the answers
// as received (the proposals', the places asked since) and the place chosen. null when there is nothing to join
export function feedbackState({ city, participants, placeType, meetingTime, shown }) {
    if (!participants.length && !shown) return null;
    const where = city ? { city: city.id } : {};
    if (shown) {
        return { ...where, ...shown.question, answer: shown.answer, places: shown.placeAnswers, selected: shown.selected };
    }
    return { ...where, meetingTime, placeType, participants };
}

// What the state holds, in words, for the visitor to see before sending it
export function stateSummary(state) {
    const n = state.participants.length;
    const lines = [`La position de ${plural(n, 'participant')} sur la carte, avec ${n > 1 ? 'leurs' : 'ses'} modes de transport et nombres de personnes (pas les adresses saisies).`];
    lines.push(`La ville, le type de lieu (${PLACE_TYPES[state.placeType] ?? state.placeType}) et l'heure du rendez-vous (${state.meetingTime.slice(11)}).`);
    if (state.answer) {
        const { places, proposals, zones } = state.answer;
        const names = proposals.map(j => places[j].name);
        lines.push(names.length
            ? `Le résultat affiché, avec les trajets de chacun : ${names.join(', ')}.`
            : 'Le résultat affiché : aucun lieu atteignable par tous.');
        const others = zones.flatMap(z => z.others);
        const chosen = state.selected < places.length ? places[state.selected] : others[state.selected - places.length];
        if (chosen && !proposals.includes(state.selected)) lines.push(`Le lieu choisi : ${chosen.name}.`);
    }
    return lines;
}

// Everything a feedback sends, in words, following the box: the state's details only when it is ticked
export function sentSummary(state, consent) {
    const lines = ['Votre note et votre commentaire, et le type d\'écran (téléphone ou ordinateur).'];
    if (state && consent) return [...lines, ...stateSummary(state)];
    if (state) lines.push('Ni les positions ni le résultat : la case n\'est pas cochée.');
    return lines;
}

// The dialog: dialog the <dialog> element, getState() the page's state when it opens (feedbackState), phone() whether
// the page is in its phone layout. Returns { open }
export function createFeedback({ dialog, getState, phone }) {
    const form = dialog.querySelector('form');
    const stars = [...form.querySelectorAll('[name="rating"]')];
    const comment = form.querySelector('[name="comment"]');
    const consent = form.querySelector('[name="consent"]');
    const stateBlock = dialog.querySelector('.feedback-state');
    const summary = dialog.querySelector('.feedback-summary');
    const status = dialog.querySelector('.feedback-status');
    const send = form.querySelector('[type="submit"]');
    const thanks = dialog.querySelector('.feedback-thanks');
    let state = null;

    const setStatus = text => {
        status.textContent = text;
        status.hidden = !text;
    };

    // A click on the star already chosen takes the rating back: it is optional
    let rating = null;
    stars.forEach(star => star.addEventListener('click', () => {
        if (rating === star.value) {
            star.checked = false;
            rating = null;
        } else {
            rating = star.value;
        }
    }));

    function reset() {
        stars.forEach(star => { star.checked = false; });
        rating = null;
        comment.value = '';
    }

    function showSummary() {
        summary.replaceChildren(...sentSummary(state, consent.checked).map(line => {
            const li = document.createElement('li');
            li.textContent = line;
            return li;
        }));
    }
    consent.addEventListener('change', showSummary);

    function open() {
        state = getState();
        stateBlock.hidden = !state;
        consent.checked = false;
        showSummary();
        setStatus('');
        form.hidden = false;
        thanks.hidden = true;
        dialog.showModal();
    }

    form.addEventListener('submit', async e => {
        e.preventDefault();
        if (!rating && !comment.value.trim()) return setStatus('Choisissez une note ou écrivez un commentaire.');
        send.disabled = true;
        setStatus('Envoi…');
        try {
            await sendFeedback(feedbackOf({ rating: rating && Number(rating), comment: comment.value, phone: phone(),
                consent: consent.checked, state }));
            reset();
            form.hidden = true;
            thanks.hidden = false;
            thanks.querySelector('button').focus();
        } catch (err) {
            if (!(err instanceof ApiError)) console.error(err);
            setStatus(err instanceof ApiError ? err.message : 'L\'envoi a échoué. Réessayez dans un instant.');
        } finally {
            send.disabled = false;
        }
    });
    dialog.querySelectorAll('[data-action="close"]').forEach(button => button.addEventListener('click', () => dialog.close()));
    // A click outside the box (on the backdrop, which belongs to the dialog element itself) closes it
    dialog.addEventListener('click', e => { if (e.target === dialog) dialog.close(); });

    return { open };
}
