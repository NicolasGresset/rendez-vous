// steps.js - Phones: the page in three screens, one at a time (participants, then place and time, then the
// proposals with the map); computers show everything at once. The step is body[data-step], the CSS hides the rest.
// Each screen reached is a history entry, so that the phone's back button goes back a screen, not off the site.

export const PHONE = '(max-width: 768px)';
export const STEPS = ['participants', 'meeting', 'results'];

// available(step): whether it can be shown now (the results once there are some), onShow(step): after it is shown
export function createSteps({ available = () => true, onShow = () => {} } = {}) {
    const phone = window.matchMedia(PHONE);
    let step = 'participants';

    function show(name) {
        step = name;
        document.body.dataset.step = name;
        if (phone.matches) window.scrollTo({ top: 0, behavior: 'instant' });
        onShow(name);
    }

    // The entry of the page itself is the first screen
    window.history.replaceState({ ...window.history.state, step: 'participants' }, '');
    window.addEventListener('popstate', e => {
        const wanted = STEPS.includes(e.state?.step) ? e.state.step : 'participants';
        if (available(wanted)) return show(wanted);
        // Results gone since (a participant or the place type changed): the screen before them
        window.history.replaceState({ ...e.state, step: 'meeting' }, '');
        show('meeting');
    });

    return {
        current: () => step,
        // Forward: a new history entry on phones (on computers the step changes nothing visible)
        go(name) {
            if (name === step) return onShow(name);
            if (phone.matches) window.history.pushState({ step: name, pushed: true }, '');
            show(name);
        },
        // Back to a screen: through the history when this page added the entry, else at once
        back(name) {
            if (window.history.state?.pushed && STEPS.indexOf(window.history.state.step) > STEPS.indexOf(name)) return window.history.back();
            show(name);
        },
    };
}
