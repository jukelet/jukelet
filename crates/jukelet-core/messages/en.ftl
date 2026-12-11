# The core's messages in English (ADR 0024, ADR 0034). Every message is in every catalogue, with the same values.

# What plays now, by the title its source gives (F-ACT-8).
# $title (text): the title.
now-playing = Now playing: { $title }.

# What plays now, by the title and the artist its source or the output gives (F-ACT-8).
# $title (text): the title.
# $artist (text): the artist.
now-playing-by = Now playing: { $title }, by { $artist }.

# What plays now, by the artist alone, where the output names no title (F-ACT-8).
# $artist (text): the artist.
now-playing-artist = Now playing a song by { $artist }.

# A station that does not say what it plays (F-ACT-8).
station-does-not-say = This station does not say what it plays.

# The household's own words, as the feedback of a rule gives them (F-RULE-5, D110): said as they are written.
# $words (text): the words.
household-words = { $words }

# The name of a key, as it is drawn, for "what's this?" (F-ACT-9): said as it is written.
# $name (text): the name.
tile-name = { $name }

# An item was pinned from exploration to a screen of the library (F-EXP-6).
# $screen (text): the screen's name.
pinned = Pinned to { $screen }.

# The household's time, from a clock it trusts (F-ACT-10).
# $hour (number): the hour, 0 to 23.
# $minute (text): the minute, two digits.
time-now = It is { $hour }:{ $minute }.

# The household's time, from a clock not synchronised or the last time known moved on by running time (F-ACT-10).
# $hour (number): the hour, 0 to 23.
# $minute (text): the minute, two digits.
time-about = It is about { $hour }:{ $minute }.

# The node does not know the time: it has not read a clock since it started (F-ACT-10).
time-unknown = I don't know what time it is.

# Who is listening: the station's active profile (F-ACT-10).
# $name (text): the profile's name.
listening = { $name } is listening.

# Who is listening, where the station's active profile is private: it is not named (F-ACT-10, C-04).
listening-private = A private profile is listening.
