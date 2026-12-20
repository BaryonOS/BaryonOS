"""Solo pencil scores. Each line is a melody in its own right.
Each entry gives pulse in quarter notes per minute, then
pitch : sixteenths to next attack : touch : optional held percentage.
The last length is time to key release. No chords or pedal.
"""
PENCIL = {
    # Two light pickup notes, then one broad high note. Fall back into the pickup.
    "01": (96, "F#4:1:55 A4:1:64 E5:4:79 C#5:2:66 B4:2:59 A4:6:62"),
    # A descending sigh, interrupted by a single upward answer.
    "02": (84, "F5:3:70 E5:1:56 C5:4:62 D5:2:68 G4:2:53 A4:6:61"),
    # A low repeated question becomes one forward gesture.
    "03": (108, "B3:2:65:74 B3:1:54:81 E4:3:77 F#4:2:63 D#4:2:58 B3:6:66"),
    # The same pitch on opposite sides of a single breath.
    "04": (88, "D4:4:63 D5:3:75 C5:1:62 A4:2:55 G4:4:65"),
    # Spring away from a held note, turn twice around the destination.
    "05": (115, "Bb4:4:74 G4:1:60 Bb4:1:64 C5:2:72 A4:2:60 F4:2:51 G4:6:65"),
    # A low, legato line with a small semitone inflection at its highest point.
    "06": (78, "A3:2:57 C4:3:67 B3:1:51 E4:4:74 F4:1:59 E4:1:57 C4:5:63"),
    # A call and a shorter echo, with the point of arrival above the call.
    "07": (112, "E4:1:50 F#4:1:61 A4:3:70:86 E4:1:54 F#4:2:64 B4:6:77"),
    # Four notes. The weight belongs to the third, on the low side of the leap.
    "08": (76, "Db5:2:58 Ab4:2:63 Eb4:4:72 F4:6:61"),
    # A lilting 6/8 pair of equal spans and a long answer.
    "09": (115, "G4:3:72 B4:2:62 A4:1:54 D5:3:77 C5:2:66 B4:1:58 G4:6:64"),
    # Start on a long bright note, gather momentum below, end on the upper turn.
    "10": (102, "C#5:5:71 G#4:1:46 A4:1:55 B4:1:64 E5:3:77 D#5:1:63 B4:6:66"),
}

def phrase(entry, flex=None):
    tempo, text = entry
    tokens = text.split()
    if flex is None:
        flex = [0]*(len(tokens)+1)
    assert len(flex)==len(tokens)+1 and flex[0]==0
    beats = 0
    notes = []
    for i, token in enumerate(tokens):
        name, span, touch, *held = token.split(':')
        start = round(beats * 15000 / tempo)+flex[i]
        beats += int(span)
        length = round(beats * 15000 / tempo)+flex[i+1]-start
        notes.append(('piano', start, name, round(length * (int(held[0]) if held else 98) / 100), int(touch), 0))
    assert all(t+d <= u for (_,t,_,d,_,_),(_,u,*_) in zip(notes,notes[1:]))
    return notes


# Revisions made after playing the pencil score on one keyboard. The pulse is
# unchanged inside each line. Only the small, written timing offsets below bend it.
TAKES = {
    # Give the E its full value and taper both steps back to A.
    "01": (91, "F#4:1:58 A4:1:65 E5:4:75 C#5:2:64 B4:2:56 A4:6:62"),
    # Take the downward turn in one breath. Let the falling third answer it.
    "02": (84, "F5:3:70 E5:1:54 C5:3:60 A4:1:52 D5:4:68 C5:6:57"),
    # The repeat is now a pickup, the accented note comes after it.
    "03": (114, "B3:2:60:86 B3:1:53:90 F#4:3:74 E4:2:62 C#4:1:53 D#4:3:69 B3:5:61"),
    "04": PENCIL["04"],
    # Lean on the downbeat. Let the turn open into a sixth.
    "05": (112, "Bb4:4:71 G4:1:53 Bb4:1:61 C5:2:69 F4:2:55 D5:6:72"),
    "06": (82, "A3:2:55 C4:3:63 B3:1:53 E4:4:72 F4:1:65 E4:1:57 C4:6:61"),
    "07": PENCIL["07"],
    "08": (81, "Db5:2:63 Ab4:2:57 Eb4:4:69 F4:6:62"),
    # Two equal downbeats, the second redirected by a short upper neighbour.
    "09": (100, "G4:3:66 B4:2:67 A4:1:54 D5:3:74 E5:1:56 D5:2:61 G4:6:65"),
    # Let the three short notes lead to the peak without a break.
    "10": (101, "C#5:5:68 G#4:1:51 A4:1:56 B4:1:65 E5:3:74 D#5:1:63 B4:6:61"),
}

# Relative to the pulse in ms, one value per onset plus the final release.
FLEX = {
    "01": [0,-5,7,5,14,42,99],
    "02": [0,10,9,-4,20,49,115],
    "03": [0,0,-6,9,7,4,29,60],
    "04": [0,21,38,28,47,105],
    "05": [0,7,3,-8,14,38,93],
    "06": [0,19,30,29,52,47,73,170],
    "07": [0,3,-8,13,8,7,83],
    "08": [0,28,48,107,153],
    "09": [0,4,9,-5,4,10,41,97],
    "10": [0,18,16,5,9,22,49,101],
}
