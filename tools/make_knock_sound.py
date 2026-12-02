"""Writes assets/audio/knock.wav: two light knuckle taps on a wooden table (the table ping sound).

Each tap is a few quickly decaying low tones (the table's body) plus a very short burst of
filtered noise (the knuckle's contact). Run from the repository root: python tools/make_knock_sound.py
"""
import math
import random
import struct
import wave

SAMPLE_RATE = 44100
PEAK_LEVEL = 0.38  # "light": well under full scale
SECONDS_BETWEEN_TAPS = 0.13
TOTAL_SECONDS = 0.42

# (frequency in Hz, loudness, decay rate per second) of the wood's resonances.
BODY_RESONANCES = [(165.0, 1.0, 38.0), (310.0, 0.55, 55.0), (585.0, 0.3, 80.0), (1240.0, 0.12, 140.0)]
CONTACT_NOISE_SECONDS = 0.006
CONTACT_NOISE_LOUDNESS = 0.35


def tap_sample(seconds_since_tap, noise):
    if seconds_since_tap < 0:
        return 0.0
    # A 1.5 ms attack so the tap doesn't click.
    attack = min(1.0, seconds_since_tap / 0.0015)
    body = sum(
        loudness * math.exp(-decay * seconds_since_tap) * math.sin(2 * math.pi * frequency * seconds_since_tap)
        for frequency, loudness, decay in BODY_RESONANCES
    )
    contact = 0.0
    if seconds_since_tap < CONTACT_NOISE_SECONDS:
        contact = CONTACT_NOISE_LOUDNESS * noise * (1 - seconds_since_tap / CONTACT_NOISE_SECONDS)
    return attack * (body + contact)


def main():
    random.seed(7)
    sample_count = int(TOTAL_SECONDS * SAMPLE_RATE)
    smoothed_noise = 0.0
    samples = []
    for index in range(sample_count):
        seconds = index / SAMPLE_RATE
        # Low-passed noise sounds like a soft knuckle rather than a hiss.
        smoothed_noise += 0.25 * (random.uniform(-1, 1) - smoothed_noise)
        first_tap = tap_sample(seconds, smoothed_noise)
        second_tap = 0.8 * tap_sample(seconds - SECONDS_BETWEEN_TAPS, smoothed_noise)
        samples.append(first_tap + second_tap)
    loudest = max(abs(sample) for sample in samples)
    fade_samples = int(0.03 * SAMPLE_RATE)
    frames = bytearray()
    for index, sample in enumerate(samples):
        fade_out = min(1.0, (sample_count - index) / fade_samples)
        value = sample / loudest * PEAK_LEVEL * fade_out
        frames += struct.pack("<h", int(max(-1.0, min(1.0, value)) * 32767))
    with wave.open("assets/audio/knock.wav", "wb") as output:
        output.setnchannels(1)
        output.setsampwidth(2)
        output.setframerate(SAMPLE_RATE)
        output.writeframes(bytes(frames))


if __name__ == "__main__":
    main()
