// geocode.js - French national address base and points of interest (IGN Géoplateforme), restricted
// to the city's area: what is typed in an address field, and the address of a position

import { inArea } from './city.js';

const SHOWN = 6;
const ASKED = 20; // more than shown: those out of the area are left out

const ADDRESS_KINDS = { housenumber: 'adresse', street: 'voie', municipality: 'commune', locality: 'lieu-dit' };

// What is typed, completed: addresses of the national address base and points of interest of the BD TOPO.
// The /search endpoint, not /completion, which loses a word being typed ("4 place guy her" found nothing,
// measured by scripts/geocode-compare.js on 2026-12-09); a point of interest shows its category. The service knows no
// area: the départements bound it (departments, city.js departmentsOf), without which the city's addresses are drowned in
// the whole country's (measured 2026-12-15, docs/pipeline.md § 2)
export async function suggestPlaces(text, city, departments) {
    const params = new URLSearchParams({
        q:            text,
        index:        'address,poi',
        limit:        ASKED,
        autocomplete: 1,
        lat:          city.center.lat,
        lon:          city.center.lon,
    });
    if (departments.length) params.set('depcode', departments.join(','));
    const res = await fetch(`https://data.geopf.fr/geocodage/search?${params}`);
    if (!res.ok) throw new Error(`Geocoding search failed: ${res.status}`);
    return ((await res.json()).features || []).map(({ geometry, properties: p }) => ({
        label: p._type === 'poi' ? [p.toponym, [p.city].flat()[0]].filter(Boolean).join(', ') : p.label,
        kind:  p._type === 'poi' ? [p.category].flat()[0] || '' : ADDRESS_KINDS[p.type] || p.type || '',
        lat:   geometry.coordinates[1],
        lon:   geometry.coordinates[0],
    })).filter(place => inArea(city.startArea, place)).slice(0, SHOWN);
}

// Nearest address of a position, null if none or unavailable
export async function reverseGeocode(lat, lon) {
    try {
        const res = await fetch(`https://data.geopf.fr/geocodage/reverse?${new URLSearchParams({ lat, lon, limit: 1 })}`);
        if (!res.ok) throw new Error(`Reverse geocoding failed: ${res.status}`);
        return (await res.json()).features?.[0]?.properties.label || null;
    } catch (err) {
        console.error(err);
        return null;
    }
}
