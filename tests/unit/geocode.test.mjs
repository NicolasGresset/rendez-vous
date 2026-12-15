// Address suggestions of the IGN Géoplateforme: the endpoint asked, and its answer turned into suggestions.
import assert from 'node:assert/strict';
import { test } from 'node:test';
import { suggestPlaces } from '../../js/geocode.js';

const TOULOUSE = { center: { lat: 43.6, lon: 1.44 }, startArea: { minLat: 43.32, maxLat: 43.85, minLon: 1.1, maxLon: 1.72 } };

// The /search endpoint (/completion loses a word being typed), in the city's départements, addresses and places
test('suggestions come from /search, in the départements given, while typing', async t => {
    const asked = [];
    t.mock.method(globalThis, 'fetch', async url => {
        asked.push(new URL(url));
        return new Response(JSON.stringify({ type: 'FeatureCollection', features: [] }));
    });
    assert.deepEqual(await suggestPlaces('4 place guy her', TOULOUSE, ['31', '81']), []);
    const [url] = asked;
    assert.equal(`${url.origin}${url.pathname}`, 'https://data.geopf.fr/geocodage/search');
    assert.equal(url.searchParams.get('q'), '4 place guy her');
    assert.equal(url.searchParams.get('index'), 'address,poi');
    assert.equal(url.searchParams.get('depcode'), '31,81');
    assert.equal(url.searchParams.get('autocomplete'), '1');
    assert.equal(url.searchParams.get('lat'), '43.6');
    assert.equal(url.searchParams.get('lon'), '1.44');
    await suggestPlaces('4 place guy her', TOULOUSE, []);
    assert.equal(asked[1].searchParams.has('depcode'), false, 'départements not known');
});

// An address out of the area would be refused by the API once chosen
test('six suggestions at most, none out of the city\'s area', async t => {
    const at = (lat, lon, label) => ({ geometry: { coordinates: [lon, lat] }, properties: { _type: 'address', label, type: 'street' } });
    const features = [at(43.11, 0.72, 'Saint-Gaudens'), ...Array.from({ length: 8 }, (_, i) => at(43.6, 1.4 + i / 100, `rue ${i}`))];
    t.mock.method(globalThis, 'fetch', async () => new Response(JSON.stringify({ features })));
    assert.deepEqual((await suggestPlaces('rue', TOULOUSE, ['31'])).map(s => s.label), [0, 1, 2, 3, 4, 5].map(i => `rue ${i}`));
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
    assert.deepEqual(await suggestPlaces('capitole', TOULOUSE, ['31']), [
        { label: '4 Place Guy Hersant 31400 Toulouse', kind: 'adresse', lat: 43.577272, lon: 1.443925 },
        { label: 'Capitole, Toulouse', kind: 'station de métro', lat: 43.604619, lon: 1.445213 },
    ]);
});

test('a failure of the service is an error', async t => {
    t.mock.method(globalThis, 'fetch', async () => new Response('', { status: 504 }));
    await assert.rejects(suggestPlaces('capitole', TOULOUSE, ['31']), /504/);
});
