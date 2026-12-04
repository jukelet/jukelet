# The core's messages in Polish (ADR 0024, ADR 0034). Every message is in every catalogue, with the same values.

# What plays now, by the title its source gives (F-ACT-8).
# $title (text): the title.
now-playing = Teraz gra: { $title }.

# A station that does not say what it plays (F-ACT-8).
station-does-not-say = Ta stacja nie mówi, co gra.

# A profile has had all the stories of the day (F-RULE-1).
limit-reached = To była ostatnia bajka na dziś.

# How many stories a profile may still hear today (F-ACT-10).
# $count (number): how many.
stories-left = { $count ->
    [0] Na dziś nie zostało już żadnych bajek.
    [one] Na dziś została jeszcze jedna bajka.
    [few] Na dziś zostały jeszcze { $count } bajki.
   *[many] Na dziś zostało jeszcze { $count } bajek.
}
