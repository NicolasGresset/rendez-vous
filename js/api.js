// api.js - The calls to the service's API (docs/architecture.md § API contract). On the developer's machine they go
// through the dev server (scripts/dev-server.js relays /v1/), the API accepting only the site's origin.

const LOCAL = ['localhost', '127.0.0.1'].includes(globalThis.location?.hostname);
const API = LOCAL ? '' : 'https://api.onsevoitou.fr';
const ANSWER_TIMEOUT_MS = 5000;

// A refusal or a failure of the API, its message ready to show. participant: the index of the one concerned
export class ApiError extends Error {
    constructor(message, participant = null) {
        super(message);
        this.name = 'ApiError';
        this.participant = participant;
    }
}

const UNAVAILABLE = 'Service momentanément indisponible. Réessayez dans un instant.';

const inSeconds = seconds => (seconds < 90 ? `${seconds} s` : `${Math.ceil(seconds / 60)} min`);

// What to tell the visitor for an error code of the API, about the city of this name
export function errorMessage(body, cityName) {
    const who = body.participant != null ? `participant ${body.participant + 1}` : 'participant';
    switch (body.error) {
    case 'rate_limited': return `Beaucoup de calculs d'affilée : réessayez dans ${inSeconds(body.retryAfter)}.`;
    case 'busy': return `Beaucoup de calculs en ce moment : réessayez dans ${inSeconds(body.retryAfter)}.`;
    case 'timeout': return 'Le calcul a pris trop de temps. Réessayez dans un instant.';
    case 'time_out_of_range': return 'Cet horaire n\'est plus disponible : choisissez-en un autre.';
    case 'outside_area': return `L'adresse du ${who} est trop loin de ${cityName}.`;
    case 'invalid_people': return `Le nombre de personnes du ${who} doit être entre 1 et 15.`;
    case 'invalid_participants': return 'Il faut entre 2 et 10 participants.';
    default: return UNAVAILABLE;
    }
}

// What to tell the visitor for an error code of the feedback's route
export function feedbackErrorMessage(body) {
    switch (body.error) {
    case 'rate_limited': return `Beaucoup d'avis d'affilée : réessayez dans ${inSeconds(body.retryAfter)}.`;
    case 'body_too_large': return 'Ce résultat est trop volumineux pour être joint : envoyez l\'avis sans lui.';
    case 'invalid_comment': return 'Le commentaire est trop long (2 000 caractères au plus).';
    default: return 'L\'envoi a échoué. Réessayez dans un instant.';
    }
}

async function post(path, body, signal, messageOf) {
    let res;
    try {
        res = await fetch(`${API}${path}`, { method: 'POST', headers: { 'Content-Type': 'application/json' }, body: JSON.stringify(body), signal });
    } catch (err) {
        if (err.name === 'AbortError') throw err;
        throw new ApiError(messageOf({}));
    }
    const answer = await res.json().catch(() => ({}));
    if (!res.ok) throw new ApiError(messageOf(answer), answer.participant ?? null);
    return answer;
}

async function get(path, signal) {
    const res = await fetch(`${API}${path}`, { signal });
    if (!res.ok) throw new Error(`${path} failed: ${res.status}`);
    return res.json();
}

// The cities served: { id, name, timezone, area, startArea, center, days, credits, available }
export const askCities = async () => (await get('/v1/cities', AbortSignal.timeout(ANSWER_TIMEOUT_MS))).cities;
// A city's places, for the address search: ~0.5 to 1 MB, kept by the browser until they change
export const askPlaces = city => get(`/v1/${city.id}/places`);

const askAbout = (city, route, body, signal) => post(`/v1/${city.id}/${route}`, body, signal, error => errorMessage(error, city.name));
export const askProposals = (city, question, signal) => askAbout(city, 'proposals', question, signal);
export const askPlace = (city, question, id, signal) => askAbout(city, 'place', { ...question, place: id }, signal);
export const sendFeedback = feedback => post('/v1/feedback', feedback, undefined, feedbackErrorMessage);

// Opens the connection that the computation will reuse, and tells whether the service answers
export async function warmUp() {
    try {
        return (await fetch(`${API}/v1/health`, { signal: AbortSignal.timeout(ANSWER_TIMEOUT_MS) })).ok;
    } catch {
        return false;
    }
}

export { UNAVAILABLE };
