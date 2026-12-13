# Jukelet – Reference scenarios

> Version 0.1 (draft, 2026-11-29). Scenarios S-01 to S-18 come from `requirements.md` section 10, with the changes
> agreed in `open-questions.md`; S-19 to S-31 are new.

Each scenario is a test of the domain model and the application API. The acceptance criteria are written so that
they can run automatically in demo mode (virtual surfaces, simulated outputs and sources, a controllable clock).
The milestone is the first release in which the whole scenario passes; milestones are defined in `roadmap.md`.
Scenarios marked **[arch]** check the model only.

The household used throughout: Mia (5) and Leo (8) with their own profiles, Dad with a private profile, a shared
"Family" profile; a Stream Deck XL in Mia's room, a Stream Deck Mini in Leo's room, a Stream Deck and a card
reader forming one station in the living room; one speaker per room.

## Listening

### S-01 Continue a series
Mia presses "Fireman Sam" and hears the episode that comes next, out of 70.

- Given a series of 70 episodes in *next* mode with 11 finished for Mia, pressing the tile on Mia's surface
  starts episode 12 from its beginning; the tile shows the badge "12/70" once the episode finishes.
- Given the same series in *resume* mode and episode 12 interrupted at 4:10, pressing the tile starts episode 12
  at 4:10.
- Leo's progress in the same series is unaffected.
- When the episode ends and the behaviour says "next series episode", episode 13 starts and counts towards the
  daily limit only if the limit rule counts automatic starts.

Requirements: F-PRG-1 to F-PRG-4, F-PRG-7, F-BEH-2, F-RULE-1. Milestone: 0.2.

### S-02 Card starts a song; removing it pauses
Mia taps a dinosaur card; her favourite song plays; removing the card pauses it.

- Tapping the card on a reader starts the assigned item in the profile of the reader's station.
- On a reader that reports removal, taking the card away pauses; tapping the same card within the configured
  time resumes at the stored position.
- On a reader that does not report removal, nothing happens on removal and the panel says so for that reader.
- An unknown card produces feedback on the station and appears in the panel's list of recent cards.

Requirements: F-CS-5, F-CS-9, F-RULE-5. Milestone: when the project has a card reader, by 1.0 or after it
(moved from 0.2 by the owner on 2026-12-01).

### S-03 "What's this song?" during radio
During radio Mia presses "what's this song?"; the speaker says artist and title and returns to the radio.

- With stream metadata available, the announcement speaks artist and title in the profile's voice and language.
- Without metadata, the announcement says that the station does not tell.
- After the announcement the same station plays again at the previous volume.
- The interruption is not recorded in history, progress or limits.

Requirements: F-ACT-8, F-ACT-11, F-OUT-7, F-PRG-9. Milestone: 0.3.

### S-04 Evening
At 8 pm the volume drops, the Evening mode starts on Mia's surface and 20 minutes after the last press the music
fades out; a member can still turn it up. (Reworded per Q-05: a mode, not a profile.)

- At 20:00 a one-off action sets the volume of Mia's speaker to 20 %.
- At 20:00 the mode "Evening" becomes active on Mia's surface: only the lullaby screen is shown. The active
  profile is still Mia; her story limit and series progress are unchanged.
- 20 minutes after the last press on the surface, playback fades out and stops; the position is stored.
- A member raises the volume from the WebUI to 30 % without being asked for an override, because the 20:00 change
  was a one-off action and no standing restriction applies.

Requirements: F-RULE-0, F-RULE-2, F-RULE-7, F-PRF-13. Milestone: 0.3.

### S-19 Authorisation expired
The Spotify sign-in has expired after six months.

- Spotify tiles show the "authorisation needed" badge; pressing one gives feedback and plays nothing.
- Files, radio, rules and limits work as before.
- The panel shows one notice with a "sign in again" action; after signing in, tiles recover without a restart.

Requirements: F-SRC-9, NF-OFF-2, NF-OFF-5. Milestone: 0.4.

### S-22 Playback started elsewhere
Someone starts a playlist on the living room speaker from the Spotify app.

- The now-playing tile shows the track, with no profile badge.
- Pause and volume work from the living room station within the Family profile's limits.
- Nothing is written to history, progress or limit counters.
- A previously remembered Jukelet session on that speaker can still be resumed by its owner.

Requirements: F-SES-8, F-PRG-6, non-goals. Milestone: 0.4.

### S-29 Announcement over service content
Mia presses "what's this song?" while a Spotify track plays.

- The track carries the content-policy flag "no overlap"; the announcement strategy chosen is pause → announce →
  resume, even on an output that supports ducking.
- For a local file on the same output, ducking is used.
- An alarm rule whose content resolves to an item flagged "no alarm use" is rejected when the rule is saved, with
  the reason shown.

Requirements: F-OUT-7, F-OUT-8. Milestone: 0.4.

## Profiles, limits and shared speakers

### S-08 Private profile
Dad enables his private profile on the living room station from his phone; it cannot be selected on the device.

- The profile switcher on the device lists only the public profiles configured for the station.
- After Dad's switch from the WebUI the station shows Dad's screens; the active-profile widget, the MQTT state
  and the Home Assistant entity show "private", never the profile's name.
- Dad's profile has history switched off: nothing he plays appears in history or statistics.
- Dad switches the station back to "Family" on the device, which his profile allows.

Requirements: F-PRF-3, F-PRF-7, F-STAT-6, NF-PRIV-1, C-04. Milestone: 0.5.

### S-09 PIN-protected profile
Mia tries to switch to her brother's profile on her Stream Deck.

- Selecting "Leo" opens a digit screen laid out for the device's keys.
- A wrong PIN gives feedback; after the configured number of failures the switcher is locked for the configured
  time, and the attempt is recorded as a blocked interaction.
- A member's card on the station's reader is accepted in place of the PIN.

Requirements: F-PRF-4, F-PRF-10, F-RULE-5. Milestone: 0.2; the card criterion with S-02.

### S-14 Takeover and "back to mine"
Dad listens from his private profile in the living room. Mia taps her "it's me" card and starts a story.

- The card switches the living room station to Mia's profile (the profile is selectable there).
- Mia's story takes over the speaker; a new session owned by Mia starts; the story counts towards Mia's limit.
- Dad's session is remembered with track, position and queue; Dad chooses "back to mine" in the WebUI; his music
  resumes and Mia's story is stored at the position where it stopped.
- Variant: Dad's session is protected. Mia's play command is refused with feedback; her "quieter" and "pause"
  work.
- On Mia's surface the now-playing tile shows "another profile" for Dad's session and the track's title.

Requirements: F-SES-1, F-SES-4, F-SES-5, F-SES-6, F-PRF-11. Milestone: 0.5.

### S-15 Whose volume limit
Dad set the volume to 60 % from his phone; Mia presses "louder" (her limit is 35 %).

- The volume does not change and Mia's volume tile shows "max".
- Mia's "quieter" lowers the volume.
- At 20:00 the quiet-hours rule of the room's output lowers the volume to its ceiling for every profile, including
  Dad's private one.
- Dad raising the volume above the ceiling from the WebUI is asked "override until …?"; the override is written
  to the audit log and ends at the chosen time.

Requirements: F-RULE-3, F-RULE-7, F-SES-2, F-SES-3, C-01. Milestone: 0.5.

### S-17 Forgotten private profile
Dad enabled his private profile on the living room station and left.

- After 30 minutes without input on the station it returns to "Family" with Family's limits.
- Dad's music keeps playing; the session stays his.
- The return cannot be switched off for a private profile, only its delay can be changed.

Requirements: F-PRF-8, F-PRF-12. Milestone: 0.5.

### S-18 One screen, two devices
The "Stories" screen with 34 entries is attached to Mia's and Leo's profiles.

- On the XL (32 keys) it is paged with fixed slots for back and paging; on the Mini (6 keys) it has more pages;
  no entry is lost on either.
- A user adds a story once; both devices show it without a restart; the panel lists both profiles as users of
  the screen.
- A fixed layout variant defined for 32 keys is used on the XL; the Mini falls back to the automatic layout.

Requirements: F-SCR-1 to F-SCR-4, F-CFG-1. Milestone: 0.2.

### S-21 Two rooms, two accounts
Mia plays a Spotify story in her room while Dad plays Spotify music in the living room.

- Mia's profile resolves to the "Kids" source account, Dad's to his own; on devices that play with the account of
  whoever listens, as Spotify Connect devices do, both streams play. Speakers that play the service with an account of
  their own, as Sonos speakers do, play with the account the configuration names for each, and both streams play when it
  names two.
- With only one account, Dad's press is refused at once with feedback on its key, Mia's stream goes on, and the API says
  why: the account streams in Mia's room.
- Milestone 0.5 adds the question before a stream is taken over (WebUI) and protected sessions (ADR 0014): then Dad is
  asked, or refused only when Mia's session is protected.

Requirements: F-SRC-10, F-OUT-6, F-SES-4. Milestone: 0.4, and 0.5 for the question and protected sessions.

### S-23 A mode does not reset a limit
Mia has heard her three stories for today. At 20:00 the Evening mode starts.

- The stories category stays closed with the 🌙 badge under the Evening mode.
- The lullaby screen of the mode plays, because its items are outside the limited category.
- Limit counters before and after the mode change are identical.

Requirements: F-PRF-13, F-RULE-1, F-RULE-5. Milestone: 0.3.

### S-28 Unlock mode holds on every path
A series is in *unlock* mode for Mia; episode 5 is the first unfinished one.

- The series screen shows episodes 1 to 5.
- A card assigned to episode 9 gives the "locked" feedback on Mia's station and plays on Dad's.
- Episode 9 reached through search or the album it belongs to is shown as locked in Mia's profile.

Requirements: F-PRG-3, F-CS-5, C-07. Milestone: 0.3.

### S-30 Tablet as a surface
A tablet in Leo's room shows a virtual surface without sign-in.

- An administrator enabled the virtual surface "Leo's tablet" and bound it to the Leo profile.
- The tablet shows Leo's screens and obeys Leo's limits; the panel and other profiles are not reachable from it
  without signing in.
- Disabling the surface in the panel disconnects the tablet at once.

Requirements: F-WEB-1, F-CS-8, Q-06. Milestone: 0.5.

### S-31 One press, several actions
The tile "Quiet lullabies" on Mia's screen is bound to two steps: set the volume to 20, then play the lullabies
collection. The speaker stands at volume 45.

- Mia presses the tile: the volume is 20 before the first sound, and the lullabies play.
- The tile shows the collection's artwork and badges like any tile of that collection.
- After the lullabies end the volume is still 20; a volume key changes it as usual.
- With a rule holding `volume.max: 15`, the press sets 15, shows the ceiling's feedback and plays.
- With the daily limit reached, the press is refused with the limit's feedback and the volume stays at 45.
- "Oops" after an accidental press returns the previous track, position and volume 45.
- The same two steps on an NFC card behave identically.

Requirements: F-ACT-15, F-ACT-5, F-ACT-3, F-ACT-7, F-RULE-3, F-CS-5. Milestone: 0.2; the limit and ceiling
criteria at 0.3; the card criterion with S-02.

## Exploration

### S-06 Find an artist without a phone
A music explorer browses on a Stream Deck, finds Thelonious Monk, plays an album and pins it. (Reworded per Q-02.)

- From the Spotify library screen the explorer opens letter search, presses "M" and then "O"; results narrow after
  each letter and include "Thelonious Monk", because matching is on the start of any word.
- Tiles appear with labels at once and cover art follows; going back to a previous screen is immediate.
- Entering the artist shows albums per the behaviour cascade for dynamic screens; an album plays.
- A long press in a profile with the pin permission opens the item menu; "pin" places the album on the chosen
  library screen according to the placement rule.

Requirements: F-EXP-2, F-EXP-4, F-EXP-6, F-EXP-9, F-BEH-3, C-02, C-17. Milestone: 0.4.

### S-20 Browse a full category tree
The explorer browses radio: Radio → Jazz → Poland → station. (New, per Q-02.)

- The tree comes from the radio directory plugin's tree provider; the screens are generated, paged and cached.
- The same exploration with a tree defined in the configuration works for local folders.
- With the profile limited to the branch "Children", other branches are not shown.

Requirements: F-EXP-1, F-EXP-3, F-EXP-7, F-EXP-8, A-9. Milestone: 0.3.

## Administration and agents

### S-05 Add an artist through an agent
A user tells an AI assistant running on a computer in the household and connected to Jukelet "add the Beatles
to music". (Reworded per Q-09; assistants that connect from a vendor's cloud are not supported.)

- The agent searches, receives two candidates and asks which one.
- The agent requests a change proposal: target screen, position per the placement rule, icon. It receives a
  preview image and a change-set identifier; nothing is applied yet.
- After the user agrees, the agent applies the change set; the tile appears on every surface showing that
  screen within the screen-transition budget.
- "Undo that" reverts the change set; the audit log shows both entries with the token's user.

Requirements: F-MCP-2, F-MCP-3, F-MCP-5, F-SCR-4, F-CFG-3. Milestone: 0.6.

### S-10 Sunday review
A member checks how long Mia and Leo listened this week and removes three unused tiles.

- The dashboard shows listening time per profile and day, and lists tiles not pressed in the period.
- From the list the member opens the tile in the editor and removes it; shared screens show where else they are
  used before the removal.
- The member role sees Mia's and Leo's history; it does not see Dad's profile.

Requirements: F-STAT-2 to F-STAT-4, F-USR-1, F-SCR-1. Milestone: 0.5.

### S-13 Import a pack
A user imports the "Classic fairy tales" pack.

- Before anything changes, the import lists: a required plugin that is missing, items unavailable for the
  account, and the profiles the pack's screens will be attached to.
- Importing with the unavailable items keeps them visible with the ⚠️ badge.
- A later version of the pack shows a difference view and keeps the user's renamed tile.

Requirements: F-COL-2, F-COL-3. Milestone: 0.6.

### S-24 An agent cannot grant itself rights
An agent with an administration token asks to create a new administrator token.

- The call returns "confirmation pending" with a reference; nothing is created.
- The request appears in the WebUI for a signed-in administrator, and on a station if configured; approving it
  there completes the operation; it expires unanswered after the configured time.
- A token with the default scopes is refused outright.
- The same call arriving from a source address outside the local network, or through a proxy that the
  administrator has not configured, is refused before authentication and appears in the log.

Requirements: F-MCP-5, F-MCP-7, F-USR-2, NF-SEC-8. Milestone: 0.6.

### S-25 A broken configuration is not applied
A maker edits the configuration file and saves it with an unknown item reference.

- The change is rejected as a whole; the running configuration is unchanged; the panel and the CLI show the file,
  line and reason.
- After the fix, the change applies without a restart and affected screens redraw.
- A later change to the same screen from the panel is written into the maker's file in place: the lines, comments
  and blank lines around it stay as they were. The change is kept as a step of the configuration's history, from
  which it can be taken back, and `jukelet config diff` lists what the household's files override of the packs and
  the defaults.

Requirements: F-CFG-1, F-CFG-2, F-CFG-4. Milestone: 0.1.

## Resilience

### S-16 Evening without internet
There is no internet in the evening and the Raspberry Pi restarts.

- Lullabies from files play; Spotify tiles show the offline badge and give feedback on press.
- Library screens look the same as online (labels and cover art from the persistent cache).
- After a restart without network the daily story limit still holds the count from before the restart.
- When the network returns, tiles recover without a restart.

Requirements: NF-OFF-1 to NF-OFF-5, NF-REL-2. Milestone: 0.3.

### S-26 Unplugged device
The Stream Deck's cable is pulled and plugged in again.

- Playback and rules continue while the surface is absent; the panel shows the surface as disconnected.
- On reconnect the surface shows its current screen in its active profile within 3 seconds of the cable going in,
  without a restart.

Requirements: F-CS-4, NF-REL-1. Milestone: 0.1.

### S-27 Restart with an unknown time
A Raspberry Pi without a clock module restarts with no network; its clock is behind.

- The time service reports the time as uncertain and never earlier than the last recorded time.
- The daily limit does not reset; a schedule that would fire only because the clock jumped does not fire.
- When a time source returns and the date has changed, the limit resets once.

Requirements: NF-OFF-4. Milestone: 0.3.

## Contributors and ecosystem

### S-11 Contribute without hardware
A contributor with no Spotify account and no hardware fixes a renderer bug.

- One command after cloning starts demo mode: a virtual Stream Deck in the browser, a simulated output that plays
  in the browser, public-domain content and a sample category tree.
- The renderer's reference-image tests run locally and show a visual difference for the bug.
- The pull request shows the image difference; no secret or device is needed in CI.

Requirements: NF-DEV-1, NF-TEST-1, NF-TEST-2. Milestone: M0.

### S-12 A new source and a new magic button
A plugin author adds a Jellyfin source and a "what's the weather" button without core changes.

- The source plugin implements the source contract and passes the source contract tests against the SDK's
  simulator; its items play on every output that accepts one of the forms it offers.
- The weather button is a plugin action that uses the HTTP, template and announcement services; its spoken text is
  a translatable template.
- Both install from a file in the panel without a restart; removing them leaves tiles that point to them marked
  as unavailable.

Requirements: F-PLG-1 to F-PLG-6, F-ACT-10, A-7, A-10. Milestone: 0.7.

### S-07 Grandparents' radio [arch]
Grandparents have four large buttons with radio stations on an ESP32-P4 with no server; a user changes the
stations from another home.

- The Embedded node runs the same domain core with linked plugins only.
- The node subscribes to a configuration at a URL, verifies its signature, validates and applies it; an invalid
  document leaves the previous configuration in place.
- Secrets are entered on the device and never come from the URL.

Requirements: NF-PLAT-4, F-CFG-9, F-CS-7. Milestone: E1 (after 1.0).

## Coverage of the reference flows

The flows required by the bootstrap prompt (`architecture/flows.md`) map to scenarios as follows: tile press →
sound (S-01, S-11), continue series (S-01), what's this song (S-03, S-29), exploration (S-06, S-20), private
profile from MCP (S-08), add the Beatles (S-05), configuration change without a restart (S-25), quiet-hours rule
(S-15), takeover and return (S-14), working offline (S-16, S-27).
