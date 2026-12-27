// In the pages of the extension: its button and its keys, which are those of the small extension.
(({ button, isForPages }) => {
    // On its first start the other one may come later.
    const PAUSE = 250;
    const TRIES = 40;
    const CALLS = [
        'disable', 'enable', 'getBadgeBackgroundColor', 'getBadgeText', 'getPopup', 'getTitle',
        'setBadgeBackgroundColor', 'setBadgeText', 'setBadgeTextColor', 'setIcon', 'setPopup',
        'setTitle',
    ];

    const event = () => {
        const all = new Set();
        const own = {
            addListener: listener => { all.add(listener); },
            removeListener: listener => { all.delete(listener); },
            hasListener: listener => all.has(listener),
            hasListeners: () => all.size !== 0,
        };
        return [own, (...told) => { for (const listener of all) { listener(...told); } }];
    };

    const read = blob => new Promise(resolve => {
        const reader = new FileReader();
        reader.onload = () => resolve(reader.result);
        reader.readAsDataURL(blob);
    });
    const files = new Map();
    const ofFile = path => {
        const address = new URL(path, location.origin).href;
        if (!files.has(address)) {
            files.set(address, fetch(address).then(answer => answer.blob()).then(read));
        }
        return files.get(address);
    };
    const ofPixels = pixels => {
        const canvas = document.createElement('canvas');
        canvas.width = pixels.width;
        canvas.height = pixels.height;
        canvas.getContext('2d').putImageData(pixels, 0, 0);
        return canvas.toDataURL();
    };
    // Between two extensions goes only what JSON can say, so a picture goes as an address.
    const withPictures = async ({ path, imageData, ...rest }) => {
        const [given, convert] = imageData ? [imageData, ofPixels] : [path, ofFile];
        const isOne = typeof given === 'string' || given instanceof ImageData;
        const sizes = isOne ? [['', given]] : Object.entries(given);
        const pictures = sizes.map(async ([size, one]) => [size, await convert(one)]);
        return { ...rest, pictures: Object.fromEntries(await Promise.all(pictures)) };
    };

    let tries = TRIES;
    const ask = message => new Promise(resolve => {
        chrome.runtime.sendMessage(button, message, answer => {
            if (!chrome.runtime.lastError) {
                tries = 1;
                resolve(answer.value);
            } else if (--tries > 0) {
                setTimeout(() => ask(message).then(resolve), PAUSE);
            } else {
                tries = 1;
                resolve();
            }
        });
    });
    // One after another: a later picture must not be overtaken by an earlier one.
    let last = Promise.resolve();
    const call = name => (...given) => {
        const done = typeof given.at(-1) === 'function' ? given.pop() : undefined;
        const answer = last.then(async () => {
            const told = name === 'setIcon' ? [await withPictures(given[0])] : given;
            return ask({ name, told });
        });
        last = answer.catch(error => { console.warn(name, error); });
        return done ? void last.then(done) : answer;
    };

    const [onClicked, click] = event();
    const [onCommand, press] = event();
    const calls = Object.fromEntries(CALLS.map(name => [name, call(name)]));
    if (isForPages) {
        chrome.pageAction = { ...calls, show: calls.enable, hide: calls.disable, onClicked };
    } else {
        chrome.browserAction = { ...calls, onClicked };
    }
    chrome.commands = { getAll: call('getAll'), onCommand };
    chrome.runtime.onMessageExternal.addListener(({ clicked, command, tab }, sender) => {
        if (sender.id !== button) {
            return;
        }
        if (command !== undefined) {
            press(command);
        } else if (clicked) {
            chrome.tabs.get(tab, click);
        }
    });
})
