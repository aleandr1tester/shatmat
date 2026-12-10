Background music for ShatMat.

Every .wav and .mp3 file in this folder is played in a loop on a separate
channel: short move, capture and twilight sounds never stop the music.

theme.wav is the system theme and always plays first. User tracks follow it,
ordered by the number at the start of the file name, starting from 1:

  1.artist-title.mp3
  2.artist-title.mp3
  10.artist-title.mp3

Numbers compare as numbers (2 before 10); text compares case-insensitively.
Files without a number come after the numbered ones, alphabetically. If
theme.wav is absent, the playlist starts with the user tracks.

The bundled theme was made for the project (synthesised, no third-party
samples). Add your own tracks next to it, WAV (16-bit PCM, 22050/44100 Hz)
or MP3. Music can be enabled or disabled in Settings.
