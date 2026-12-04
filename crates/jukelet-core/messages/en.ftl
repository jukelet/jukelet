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
