// slots.js - Meeting time picker: 24 hours of quarter hours from the one already begun (the city's
// time), a time already past today meaning tomorrow; default to the first one in 30 min or more. A
// list button showing about 10 times at a time (see .slot-options), with native-select keyboard behavior

const DAY = 24 * 60;
const hhmm = minutes => `${String(Math.floor(minutes / 60) % 24).padStart(2, '0')}:${String(minutes % 60).padStart(2, '0')}`;
const clockOf = timeZone => new Intl.DateTimeFormat('en-CA', {
    timeZone, year: 'numeric', month: '2-digit', day: '2-digit', hour: '2-digit', minute: '2-digit', hourCycle: 'h23',
});

// The meeting times offered in a time zone at the instant `now`: { times: [{ date "YYYY-MM-DD", time "HH:MM" }], soon: the index of the
// default one }. The quarter hour already begun stays today (the API accepts 15 min in the past)
export function meetingTimes(now, timeZone) {
    const part = Object.fromEntries(clockOf(timeZone).formatToParts(now).map(({ type, value }) => [type, Number(value)]));
    const day = offset => new Date(Date.UTC(part.year, part.month - 1, part.day + offset)).toISOString().slice(0, 10);
    const [today, tomorrow] = [day(0), day(1)];
    const minutes = part.hour * 60 + part.minute;
    const first = Math.floor(minutes / 15) * 15;
    const times = [];
    for (let m = first; m < first + DAY; m += 15) times.push({ date: m < DAY ? today : tomorrow, time: hhmm(m % DAY) });
    return { times, soon: Math.ceil((minutes + 30 - first) / 15) };
}

// slot: the button showing the picked time, slotOptions: its list of times;
// returns a function giving the picked meeting time ("YYYY-MM-DDTHH:MM", the city's time), whose
// setTimeZone(name) offers the times of another time zone than France's, the first one, and
// select("HH:MM") picks a time when it is in the list (a replayed feedback,
// scripts/replay-feedback.js), returning whether it is
export function slotPicker(slot, slotOptions) {
    let slots = []; // meeting times, { date, time }
    let slotIndex = 0;

    // Scroll the list itself (scrollIntoView would also scroll the page)
    function revealSlot(center) {
        const li = slotOptions.children[slotIndex];
        if (center) {
            slotOptions.scrollTop = li.offsetTop - (slotOptions.clientHeight - li.offsetHeight) / 2;
        } else if (li.offsetTop < slotOptions.scrollTop) {
            slotOptions.scrollTop = li.offsetTop;
        } else if (li.offsetTop + li.offsetHeight > slotOptions.scrollTop + slotOptions.clientHeight) {
            slotOptions.scrollTop = li.offsetTop + li.offsetHeight - slotOptions.clientHeight;
        }
    }

    function selectSlot(index) {
        slotIndex = Math.max(0, Math.min(slots.length - 1, index));
        slot.textContent = slots[slotIndex].time;
        [...slotOptions.children].forEach((li, i) => li.setAttribute('aria-selected', i === slotIndex ? 'true' : 'false'));
        slotOptions.setAttribute('aria-activedescendant', `slot-option-${slotIndex}`);
        if (!slotOptions.hidden) revealSlot(false);
    }

    function openSlots() {
        slotOptions.hidden = false;
        slot.setAttribute('aria-expanded', 'true');
        revealSlot(true);
        slotOptions.focus();
    }

    function closeSlots(refocus) {
        slotOptions.hidden = true;
        slot.setAttribute('aria-expanded', 'false');
        if (refocus) slot.focus();
    }

    let timeZone = 'Europe/Paris';
    function fillSlots() {
        const { times, soon } = meetingTimes(new Date(), timeZone);
        slots = times;
        // The first time of tomorrow marked in the list only (.slot-next-day): where midnight passes
        slotOptions.innerHTML = slots.map(({ date, time }, i) => {
            const nextDay = i > 0 && date !== slots[i - 1].date ? ' class="slot-next-day"' : '';
            return `<li role="option" id="slot-option-${i}" data-index="${i}" aria-selected="false"${nextDay}>${time}</li>`;
        }).join('');
        selectSlot(soon);
    }
    fillSlots();

    slot.addEventListener('click', () => (slotOptions.hidden ? openSlots() : closeSlots(true)));
    // Closed: arrows change the time directly, as on a native select
    slot.addEventListener('keydown', e => {
        if (e.key === 'ArrowDown' && e.altKey) { e.preventDefault(); openSlots(); }
        else if (e.key === 'ArrowDown') { e.preventDefault(); selectSlot(slotIndex + 1); }
        else if (e.key === 'ArrowUp') { e.preventDefault(); selectSlot(slotIndex - 1); }
    });
    slotOptions.addEventListener('keydown', e => {
        const moves = { ArrowDown: 1, ArrowUp: -1, PageDown: 10, PageUp: -10 };
        if (e.key in moves) { e.preventDefault(); selectSlot(slotIndex + moves[e.key]); }
        else if (e.key === 'Home') { e.preventDefault(); selectSlot(0); }
        else if (e.key === 'End') { e.preventDefault(); selectSlot(slots.length - 1); }
        else if (e.key === 'Enter' || e.key === ' ' || e.key === 'Escape') { e.preventDefault(); closeSlots(true); }
        else if (e.key === 'Tab') closeSlots(false);
    });
    slotOptions.addEventListener('click', e => {
        const li = e.target.closest('li[data-index]');
        if (!li) return;
        selectSlot(Number(li.dataset.index));
        closeSlots(true);
    });
    document.addEventListener('click', e => {
        if (!slotOptions.hidden && !e.target.closest('.slot-field')) closeSlots(false);
    });

    const picked = () => `${slots[slotIndex].date}T${slots[slotIndex].time}`;
    picked.setTimeZone = name => {
        if (name === timeZone) return;
        timeZone = name;
        fillSlots();
    };
    picked.select = start => {
        const index = slots.findIndex(({ time }) => time === start);
        if (index >= 0) selectSlot(index);
        return index >= 0;
    };
    return picked;
}
