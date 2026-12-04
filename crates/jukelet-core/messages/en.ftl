# The core's messages in English (ADR 0024, ADR 0034). Every message is in every catalogue, with the same values.

# What plays now, by the title its source gives (F-ACT-8).
# $title (text): the title.
now-playing = Now playing: { $title }.

# A station that does not say what it plays (F-ACT-8).
station-does-not-say = This station does not say what it plays.

# A profile has had all the stories of the day (F-RULE-1).
limit-reached = That was the last story for today.

# How many stories a profile may still hear today (F-ACT-10).
# $count (number): how many.
stories-left = { $count ->
    [0] There are no stories left for today.
    [one] One story is left for today.
   *[other] { $count } stories are left for today.
}
