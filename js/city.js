// city.js - The city of the page: which one among those the service serves (GET /v1/cities), and its choice by the
// visitor. Each city has its address, /lyon; / is the city chosen last on this browser, else the first one served.

import { askCities } from './api.js';

const STORED = 'city';
const DEPARTMENT_SHARE = 0.01; // of the city's places: a département with less is only its edge

// The browser may refuse its storage (a setting, private browsing): the choice is then not kept
const stored = () => { try { return localStorage.getItem(STORED); } catch { return null; } };
const store = id => { try { localStorage.setItem(STORED, id); } catch { /* not kept */ } };

// The city to show, among those served: the address's, else the one chosen last, else the first. null without any
export function chooseCity(cities, pathname, last) {
    const find = id => cities.find(city => city.id === id);
    return find(pathname.slice(1)) ?? find(last) ?? cities[0] ?? null;
}

// The address of the page for a city: / stays so for the first one; an address naming no city served becomes the city's
export function pathOf(city, cities, pathname) {
    if (pathname === `/${city.id}` || (pathname === '/' && city === cities[0])) return pathname;
    return city === cities[0] ? '/' : `/${city.id}`;
}

// The départements of a city's places, from their postcodes, for the IGN's search. Empty when a postcode does not begin
// with the département's code (Corsica, overseas): the search is then not bounded by it
export function departmentsOf(places) {
    const counts = new Map();
    for (const { postcode } of places) {
        if (postcode) counts.set(postcode.slice(0, 2), (counts.get(postcode.slice(0, 2)) ?? 0) + 1);
    }
    const codes = [...counts].filter(([, n]) => n >= DEPARTMENT_SHARE * places.length).map(([code]) => code);
    return codes.some(code => ['20', '97', '98'].includes(code)) ? [] : codes.sort();
}

export const inArea = ({ minLat, maxLat, minLon, maxLon }, { lat, lon }) => lat >= minLat && lat <= maxLat && lon >= minLon && lon <= maxLon;

// Asks the cities served and settles the page's; throws when the service does not answer, or has none ready
export async function loadCity() {
    const cities = await askCities();
    const city = chooseCity(cities, window.location.pathname, stored());
    if (!city) throw new Error('no city served yet');
    const path = pathOf(city, cities, window.location.pathname);
    if (path !== window.location.pathname) {
        window.history.replaceState(window.history.state, '', path + window.location.search + window.location.hash);
    }
    return { city, cities };
}

// Writes the city's name where the page says it ([data-city]): as a list to choose from when several are served
export function showCity(city, cities) {
    document.title = document.title.replace(/, à [^,]*$/, `, à ${city.name}`);
    document.querySelectorAll('[data-credits]').forEach(el => { el.textContent = city.credits.join(', '); });
    document.querySelectorAll('[data-city]').forEach(el => {
        if (cities.length < 2) {
            el.textContent = city.name;
            return;
        }
        const select = document.createElement('select');
        select.className = 'city-select';
        select.setAttribute('aria-label', 'Ville');
        select.append(...cities.map(({ id, name, available }) => {
            const option = document.createElement('option');
            option.value = id;
            option.textContent = available ? name : `${name} (indisponible)`;
            option.selected = id === city.id;
            option.disabled = !available && id !== city.id;
            return option;
        }));
        // Another page: nothing of the question holds for another city
        select.addEventListener('change', () => {
            store(select.value);
            window.location.assign(`/${select.value}`);
        });
        // The browser's back button may show this page again as it was left
        window.addEventListener('pageshow', () => { select.value = city.id; });
        el.replaceChildren(select);
    });
}
