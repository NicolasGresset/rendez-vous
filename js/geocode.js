// geocode.js - French national address base and points of interest (IGN Géoplateforme), restricted
// to Haute-Garonne: what is typed in an address field, and the address of a position

import { TOULOUSE } from './map.js';

const ADDRESS_KINDS = { housenumber: 'adresse', street: 'voie', municipality: 'commune', locality: 'lieu-dit' };

// What is typed, completed: addresses of the national address base and points of interest of the BD TOPO.
// The /search endpoint, not /completion, which loses a word being typed ("4 place guy her" found nothing,
// measured by scripts/geocode-compare.js on 2026-12-09); a point of interest shows its category
export async function suggestPlaces(text) {
    const params = new URLSearchParams({
        q:            text,
        index:        'address,poi',
        depcode:      '31',
        limit:        6,
        autocomplete: 1,
        lat:          TOULOUSE[0],
        lon:          TOULOUSE[1],
    });
    const res = await fetch(`https://data.geopf.fr/geocodage/search?${params}`);
    if (!res.ok) throw new Error(`Geocoding search failed: ${res.status}`);
    return ((await res.json()).features || []).map(({ geometry, properties: p }) => ({
        label: p._type === 'poi' ? [p.toponym, [p.city].flat()[0]].filter(Boolean).join(', ') : p.label,
        kind:  p._type === 'poi' ? [p.category].flat()[0] || '' : ADDRESS_KINDS[p.type] || p.type || '',
        lat:   geometry.coordinates[1],
        lon:   geometry.coordinates[0],
    }));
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
