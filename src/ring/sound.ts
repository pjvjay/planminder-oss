// The ringtone, made with the Web Audio API so no sound file has to ship.

let context: AudioContext | null = null;
let timer: number | null = null;

type Tone = "ring" | "soft";

// [frequency in Hz, start offset in seconds]
const PATTERNS: Record<Tone, [number, number][]> = {
  // Two rising pairs, like a phone.
  ring: [
    [659.25, 0],
    [880, 0.16],
    [659.25, 0.5],
    [880, 0.66],
  ],
  // One quiet pair for a first reminder.
  soft: [
    [783.99, 0],
    [1046.5, 0.18],
  ],
};

function chime(audio: AudioContext, tone: Tone) {
  const volume = tone === "ring" ? 0.3 : 0.14;
  for (const [frequency, offset] of PATTERNS[tone]) {
    const start = audio.currentTime + offset;
    const oscillator = audio.createOscillator();
    const gain = audio.createGain();
    oscillator.type = "sine";
    oscillator.frequency.value = frequency;
    gain.gain.setValueAtTime(0.0001, start);
    gain.gain.exponentialRampToValueAtTime(volume, start + 0.02);
    gain.gain.exponentialRampToValueAtTime(0.0001, start + 0.42);
    oscillator.connect(gain).connect(audio.destination);
    oscillator.start(start);
    oscillator.stop(start + 0.45);
  }
}

/**
 * Starts the ringtone: "ring" repeats until stopped, "soft" plays once.
 * `onBlocked` is called each time the web view will not play sound, so the
 * caller can fall back to a system sound. `onState` is told once whether the
 * web view let the sound start ("running") or not ("suspended").
 */
export function startRingtone(tone: Tone, onBlocked: () => void, onState: (state: string) => void) {
  stopRingtone();
  const audio = new AudioContext();
  context = audio;
  const play = () => {
    if (context !== audio) return;
    if (audio.state === "running") chime(audio, tone);
    else onBlocked();
  };
  void audio
    .resume()
    .catch(() => undefined)
    .then(() => {
      if (context === audio) onState(audio.state);
      play();
    });
  if (tone === "ring") timer = window.setInterval(play, 2400);
}

export function stopRingtone() {
  if (timer !== null) window.clearInterval(timer);
  timer = null;
  void context?.close().catch(() => undefined);
  context = null;
}
