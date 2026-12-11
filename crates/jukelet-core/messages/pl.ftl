# The core's messages in Polish (ADR 0024, ADR 0034). Every message is in every catalogue, with the same values.

# What plays now, by the title its source gives (F-ACT-8).
# $title (text): the title.
now-playing = Teraz gra: { $title }.

# What plays now, by the title and the artist its source or the output gives (F-ACT-8).
# $title (text): the title.
# $artist (text): the artist.
now-playing-by = Teraz gra: { $title }. Wykonawca: { $artist }.

# What plays now, by the artist alone, where the output names no title (F-ACT-8).
# $artist (text): the artist.
now-playing-artist = Teraz gra utwór, który wykonuje { $artist }.

# A station that does not say what it plays (F-ACT-8).
station-does-not-say = Ta stacja nie mówi, co gra.

# The household's own words, as the feedback of a rule gives them (F-RULE-5, D110): said as they are written.
# $words (text): the words.
household-words = { $words }

# The name of a key, as it is drawn, for "what's this?" (F-ACT-9): said as it is written.
# $name (text): the name.
tile-name = { $name }

# An item was pinned from exploration to a screen of the library (F-EXP-6).
# $screen (text): the screen's name.
pinned = Przypięto do: { $screen }.

# The household's time, from a clock it trusts (F-ACT-10).
# $hour (number): the hour, 0 to 23.
# $minute (text): the minute, two digits.
time-now = Jest godzina { $hour }:{ $minute }.

# The household's time, from a clock not synchronised or the last time known moved on by running time (F-ACT-10).
# $hour (number): the hour, 0 to 23.
# $minute (text): the minute, two digits.
time-about = Jest około { $hour }:{ $minute }.

# The node does not know the time: it has not read a clock since it started (F-ACT-10).
time-unknown = Nie wiem, która jest godzina.

# Who is listening: the station's active profile (F-ACT-10).
# $name (text): the profile's name.
listening = Słucha { $name }.

# Who is listening, where the station's active profile is private: it is not named (F-ACT-10, C-04).
listening-private = Słucha profil prywatny.
