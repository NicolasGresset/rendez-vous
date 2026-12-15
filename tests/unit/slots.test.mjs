// The meeting times offered: 24 hours from the quarter hour already begun, the city's time, a time already past being tomorrow's.
import assert from 'node:assert/strict';
import { test } from 'node:test';
import { meetingTimes } from '../../js/slots.js';

const at = (iso, timeZone = 'Europe/Paris') => meetingTimes(new Date(iso), timeZone);
const meeting = ({ date, time }) => `${date}T${time}`;

test('a time already past today means tomorrow', () => {
    const { times, soon } = at('2026-12-14T22:10:00+01:00');
    assert.equal(times.length, 96);
    assert.equal(meeting(times[0]), '2026-12-14T22:00'); // the quarter hour already begun stays today
    assert.equal(meeting(times[7]), '2026-12-14T23:45');
    assert.equal(meeting(times[8]), '2026-12-15T00:00');
    assert.equal(meeting(times[95]), '2026-12-15T21:45');
    assert.equal(meeting(times[soon]), '2026-12-14T22:45'); // the first in 30 min or more
});

test('the default time may be tomorrow', () => {
    const { times, soon } = at('2026-12-31T23:40:00+01:00');
    assert.equal(meeting(times[soon]), '2027-01-01T00:15');
});

test('just after midnight, the whole list is today', () => {
    const { times } = at('2026-12-14T00:05:00+01:00');
    assert.equal(meeting(times[0]), '2026-12-14T00:00');
    assert.equal(meeting(times[95]), '2026-12-14T23:45');
});

test('the city\'s time, whatever the device\'s time zone', () => {
    // 22:10 UTC is 23:10 in Toulouse in winter, 00:10 the next day in summer
    assert.equal(meeting(at('2026-12-14T22:10:00Z').times[0]), '2026-12-14T23:00');
    assert.equal(meeting(at('2026-06-14T22:10:00Z').times[0]), '2026-06-15T00:00');
    assert.equal(meeting(at('2026-12-14T22:10:00Z', 'Indian/Reunion').times[0]), '2026-12-15T02:00');
});
