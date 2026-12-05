let uctParser = null;
let uctLineCount = 0;

function uctReset() {
    uctParser = new window.LogParser(0, false, [], false, false, false, null);
    uctLineCount = 0;
}

function uctParseLines(text, region, filePath, position) {
    uctParser.prepareToParseLines(false, region, [], { filePath, currentPosition: position }, false, false, null);

    const lines = text.split("\n");

    let skipped = 0;
    let first = null;

    for (let i = 0; i < lines.length; i++) {
        const line = lines[i];
        if (line.length === 0) continue;

        uctLineCount++;

        try {
            uctParser.parseLine(line);
        } catch (e) {
            skipped++;

            if (first === null) {
                first = {
                    line: uctLineCount,
                    text: line.slice(0, 300),
                    error: String((e && e.stack) || e),
                };
            }
        }
    }
    return JSON.stringify({ skipped, first });
}

function uctCollect(pushFightIfNeeded) {
    const result = uctParser.collectCommittedFights(pushFightIfNeeded);
    if (!result.fights || result.fights.length === 0) return "";

    const master = uctParser.collectMasterTable() || {};
    const details = result.logFileDetails === undefined ? "" : result.logFileDetails;
    const masterText =
        `${result.logVersion}|${result.gameVersion}|${details}\n` +
        `${master.lastAssignedActorID}\n` +
        master.actorsString +
        `${master.lastAssignedAbilityID}\n` +
        master.abilitiesString +
        `${master.lastAssignedTupleID}\n` +
        master.tuplesString +
        `${master.lastAssignedPetID}\n` +
        master.petsString;

    let eventCount = 0;
    let events = "";

    for (const fight of result.fights) {
        eventCount += fight.eventCount;
        events += fight.eventsString;
    }

    const fightsText = `${result.logVersion}|${result.gameVersion}\n${eventCount}\n` + events;
    uctParser.clearCommittedFightsAndScannedRaids();

    return JSON.stringify({
        master: masterText,
        fights: fightsText,
        fightCount: result.fights.length,
        eventCount,
        startTime: result.startTime,
        endTime: result.endTime,
        mythic: result.mythic,
    });
}

function uctTakeMessages() {
    const text = uctMessages.join("\n");
    uctMessages = [];
    return text;
}
