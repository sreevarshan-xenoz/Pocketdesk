package dev.pocketdesk.android.ui

/**
 * A computer card's menu, in headed sections (UX2): it was 13 items in one
 * flat list, longer than the screen and hard to scan. What it does there
 * first, then what the phone sends it, then its upkeep folded under one
 * "Manage" row that opens in place, Remove last. What the card itself has as
 * a button ([HostStatus.Button]) is not in it again.
 * Kept apart from Android so the grouping is tested.
 */
object CardMenu {
    enum class Action {
        WAKE, PEEK, PROGRAMS, WINDOWS, COPIES, SOUND, STATE, COMMAND,
        CAST, CAMERA, SCAN, CODES, TEXTS, PHONE_SOUND, EARLIER_COPY,
        CHECK, WAKE_SETTINGS, ALLOWED, DEVICES, INTRODUCE, RENAME, REMOVE,
    }

    enum class Kind {
        /** What it does on the computer: always open. */
        COMPUTER,

        /** What this phone sends to it: always open. */
        PHONE,

        /** Its upkeep: behind "Manage" until that is tapped. */
        MANAGE,
    }

    data class Section(val kind: Kind, val actions: List<Action>) {
        val folded: Boolean get() = kind == Kind.MANAGE
    }

    fun sections(peek: Boolean, phoneSound: Boolean, hasWake: Boolean, scan: Boolean, codes: Boolean): List<Section> = listOf(
        Section(
            Kind.COMPUTER,
            buildList {
                // An asleep computer's first need.
                if (hasWake) add(Action.WAKE)
                // BF2: a glance at its screen: the quickest.
                if (peek) add(Action.PEEK)
                add(Action.PROGRAMS)
                add(Action.WINDOWS)
                add(Action.COPIES)
                add(Action.SOUND)
                add(Action.STATE)
                add(Action.COMMAND)
            },
        ),
        Section(
            Kind.PHONE,
            buildList {
                add(Action.CAST)
                add(Action.CAMERA)
                if (scan) add(Action.SCAN)
                if (codes) add(Action.CODES)
                add(Action.TEXTS)
                // M7: Android 10 and later only.
                if (phoneSound) add(Action.PHONE_SOUND)
                add(Action.EARLIER_COPY)
            },
        ),
        Section(
            Kind.MANAGE,
            listOf(
                Action.CHECK,
                Action.WAKE_SETTINGS,
                Action.ALLOWED,
                Action.DEVICES,
                // Ecosystem phase 4: the owner's other computers, added here too.
                Action.INTRODUCE,
                Action.RENAME,
                Action.REMOVE,
            ),
        ),
    )
}
