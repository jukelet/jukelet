# When something needs attention

Jukelet's page in a browser shows a box called "Needs attention" at the top when something went wrong that someone
should know about. When nothing is wrong, there is no box. The page looks again every 15 seconds.

![The box "Needs attention", with a speaker that stopped working, a repair and a copy not made](needs-attention.png)

Each part says what happened and what to do. **Details** under it keeps Jukelet's own words, for whoever set up the
jukebox. The buttons **Try again** and **Remove notice** are there for whoever looks after Jukelet and signs in as its
administrator; everyone else is told who can do it.

## A speaker, a music source, a button panel or a link stopped working

It stopped when it failed, or when it did not answer Jukelet for five seconds. A part that does not answer holds
Jukelet for those five seconds, and then Jukelet goes on without it.

| What stopped | Meanwhile |
|---|---|
| a speaker | Jukelet cannot play on it, and what it was playing may go on |
| a music source | most of its keys show ⚠ and do not play |
| a button panel | it does not take presses |
| a link to another system | that system hears nothing from Jukelet, and what it asked for and was not done yet is dropped |

Jukelet starts it again by itself: after a second, then after longer waits, up to five minutes. When it stops working
five times within ten minutes, Jukelet stops trying.

- Press **Try again** to have Jukelet start it at once, also after Jukelet stopped trying.
- If it keeps stopping, tell whoever set up the jukebox.

## Jukelet repaired what it remembers

Jukelet remembers things such as how far each story and series got, the favourites and today's counts. When it starts
and finds that damaged, it goes back to its own latest copy that is whole, or starts afresh when there is none. The box
says which: what changed after that copy is lost. PINs, passwords and sign-ins to services are kept apart and are not
affected.

Nothing needs to be done. Press **Remove notice** once everyone who should know has read it. Jukelet keeps the
damaged data for whoever set up the jukebox, as [Backups](../run/backups.md) describes.

## Jukelet cannot make copies of what it remembers

Once a day Jukelet copies what it remembers, so that it has something to go back to. After something was deleted, it
also replaces its older copies, which still hold it, with a new one. When a copy cannot be made, the box says which
and since when. A full disk is one cause.

Jukelet keeps trying by itself, and the box goes once a copy is made. If it stays, tell whoever set up the jukebox.
