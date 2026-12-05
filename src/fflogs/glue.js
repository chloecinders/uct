var window = globalThis;
globalThis.self = globalThis;
globalThis.top = globalThis;
globalThis.parent = globalThis;

window.addEventListener = function () {};
window.removeEventListener = function () {};

var uctMessages = [];

function uctNote() {
    const text = Array.prototype.map.call(arguments, String).join(" ");
    if (uctMessages.length < 200) uctMessages.push(text);
}

globalThis.console = { log: uctNote, info: uctNote, warn: uctNote, error: uctNote, debug: uctNote };

window.setWarningText = function (text) {
    uctNote("warning: " + text);
};
window.setErrorText = function (text) {
    uctNote("error: " + text);
};
window.sendLogMessage = uctNote;
window.sendEventMessage = function () {};

if (!globalThis.crypto) {
    globalThis.crypto = {
        getRandomValues(array) {
            for (let i = 0; i < array.length; i++) array[i] = Math.floor(Math.random() * 4294967296);
            return array;
        },
    };
}
