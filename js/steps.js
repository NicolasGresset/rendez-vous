// steps.js - Phones: the page one screen at a time, a welcome saying what the tool does, then the form's three steps
// (participants, place and time, the proposals and the map); computers show everything at once. The step is body[data-step], the CSS hides the rest.
// Each screen reached is a history entry, so that the phone's back button goes back a screen, not off the site.

export const PHONE = '(max-width: 768px)';
export const STEPS = ['welcome', 'participants', 'meeting', 'results'];
// The form's steps, counted for the visitor ("Étape 1 sur 3")
export const FORM_STEPS = STEPS.slice(1);

// available(step): whether it can be shown now (the results once there are some), onShow(step): after it is shown
export function createSteps({ available = () => true, onShow = () => {} } = {}) {
    const phone = window.matchMedia(PHONE);
    let step = 'welcome';

    function show(name) {
        step = name;
        document.body.dataset.step = name;
        if (phone.matches) window.scrollTo({ top: 0, behavior: 'instant' });
        onShow(name);
    }

    // The entry of the page itself is the welcome
    window.history.replaceState({ ...window.history.state, step: 'welcome' }, '');
    window.addEventListener('popstate', e => {
        const wanted = STEPS.includes(e.state?.step) ? e.state.step : 'welcome';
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
