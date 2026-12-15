// The page's city: which one, at which address, and the départements of its places (js/city.js)
import assert from 'node:assert/strict';
import fs from 'node:fs';
import { test } from 'node:test';
import { errorMessage } from '../../js/api.js';
import { chooseCity, departmentsOf, pathOf } from '../../js/city.js';

const [toulouse, lyon, paris] = ['toulouse', 'lyon', 'paris'].map(id => ({ id }));
const cities = [toulouse, lyon, paris];

test('the address\'s city, else the one chosen last, else the first', () => {
    assert.equal(chooseCity(cities, '/lyon', 'paris'), lyon);
    assert.equal(chooseCity(cities, '/', 'paris'), paris);
    assert.equal(chooseCity(cities, '/', null), toulouse);
    assert.equal(chooseCity(cities, '/rennes', null), toulouse);
    assert.equal(chooseCity(cities, '/rennes', 'lyon'), lyon);
    assert.equal(chooseCity(cities, '/', 'a-city-gone'), toulouse);
    assert.equal(chooseCity([], '/lyon', null), null);
});

test('the address says the city shown', () => {
    assert.equal(pathOf(lyon, cities, '/lyon'), '/lyon');
    assert.equal(pathOf(toulouse, cities, '/'), '/');
    assert.equal(pathOf(toulouse, cities, '/toulouse'), '/toulouse');
    assert.equal(pathOf(paris, cities, '/'), '/paris'); // the one chosen last: the address can be shared
    assert.equal(pathOf(toulouse, cities, '/rennes'), '/');
});

test('the départements of the places, without those of the edge', () => {
    const places = (code, n) => Array.from({ length: n }, () => ({ postcode: `${code}000` }));
    assert.deepEqual(departmentsOf([...places('69', 900), ...places('38', 20), ...places('01', 40), ...places('42', 3), {}]), ['01', '38', '69']);
    assert.deepEqual(departmentsOf(places('97', 10)), []); // three digits overseas: not bounded
    assert.deepEqual(departmentsOf([]), []);
    const { places: real } = JSON.parse(fs.readFileSync(new URL('../../data/pois-toulouse.json', import.meta.url)));
    assert.deepEqual(departmentsOf(real), ['31']);
});

test('a refusal names the city', () => {
    assert.equal(errorMessage({ error: 'outside_area', participant: 1 }, 'Lyon'), 'L\'adresse du participant 2 est trop loin de Lyon.');
});
