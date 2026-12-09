// Address suggestions of the IGN Géoplateforme: the endpoint asked, and its answer turned into suggestions.
import assert from 'node:assert/strict';
import { test } from 'node:test';
import { suggestPlaces } from '../../js/geocode.js';

// The /search endpoint (/completion loses a word being typed), Haute-Garonne only, addresses and places
test('suggestions come from /search, in Haute-Garonne, while typing', async t => {
    const asked = [];
    t.mock.method(globalThis, 'fetch', async url => {
        asked.push(new URL(url));
        return new Response(JSON.stringify({ type: 'FeatureCollection', features: [] }));
    });
    assert.deepEqual(await suggestPlaces('4 place guy her'), []);
    const [url] = asked;
    assert.equal(`${url.origin}${url.pathname}`, 'https://data.geopf.fr/geocodage/search');
    assert.equal(url.searchParams.get('q'), '4 place guy her');
    assert.equal(url.searchParams.get('index'), 'address,poi');
    assert.equal(url.searchParams.get('depcode'), '31');
    assert.equal(url.searchParams.get('autocomplete'), '1');
    assert.equal(url.searchParams.get('limit'), '6');
});

// Shortened from real answers (2026-12-09): an address and a station of the metro
test('an address shows its kind, a place its category and city', async t => {
    const features = [
        { geometry: { coordinates: [1.443925, 43.577272] },
          properties: { _type: 'address', label: '4 Place Guy Hersant 31400 Toulouse', type: 'housenumber' } },
        { geometry: { coordinates: [1.445213, 43.604619] },
          properties: { _type: 'poi', toponym: 'Capitole', city: ['Toulouse'], category: ['station de métro', 'transport'] } },
    ];
    t.mock.method(globalThis, 'fetch', async () => new Response(JSON.stringify({ features })));
    assert.deepEqual(await suggestPlaces('capitole'), [
        { label: '4 Place Guy Hersant 31400 Toulouse', kind: 'adresse', lat: 43.577272, lon: 1.443925 },
        { label: 'Capitole, Toulouse', kind: 'station de métro', lat: 43.604619, lon: 1.445213 },
    ]);
});

test('a failure of the service is an error', async t => {
    t.mock.method(globalThis, 'fetch', async () => new Response('', { status: 504 }));
    await assert.rejects(suggestPlaces('capitole'), /504/);
});
