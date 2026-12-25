package dev.pocketdesk.android.control

import dev.pocketdesk.android.control.PhoneActionRule.Action
import dev.pocketdesk.android.control.PhoneActionRule.Decision
import org.junit.Assert.assertEquals
import org.junit.Assert.assertNull
import org.junit.Test

class PhoneActionRuleTest {
    private fun decide(
        action: Action = Action.SCREENSHOT,
        on: Boolean = true,
        own: Boolean = true,
        service: Boolean = true,
        sdk: Int = 34,
        locked: Boolean = false,
        awake: Boolean = true,
        screenshots: Boolean = true,
        withinBudget: Boolean = true,
        appsOn: Boolean = true,
        listed: Boolean = true,
        secureLock: Boolean = true,
    ) = PhoneActionRule.decide(
        action, on, own, service, sdk, locked, awake, screenshots, withinBudget, appsOn, listed,
        secureLock = secureLock,
    )

    @Test
    fun `an action reads back from its word, and nothing else does`() {
        assertEquals(Action.SCREENSHOT, Action.parse("screenshot"))
        assertEquals(Action.LOCK, Action.parse("lock"))
        assertNull(Action.parse("unlock"))
        assertNull(Action.parse(null))
    }

    @Test
    fun `done only with the switch, from the own computer, with the service`() {
        assertEquals(Decision.DO, decide())
        assertEquals(Decision.OFF, decide(on = false, own = false))
        assertEquals(Decision.NOT_OWN, decide(own = false))
        assertEquals(Decision.TOO_OLD, decide(sdk = 27))
        assertEquals(Decision.NO_SERVICE, decide(service = false))
        assertEquals(Decision.TOO_MANY, decide(withinBudget = false))
    }

    @Test
    fun `a screenshot needs an unlocked phone and screenshots sent, a lock neither`() {
        assertEquals(Decision.LOCKED, decide(locked = true))
        assertEquals(Decision.ASLEEP, decide(awake = false))
        assertEquals(Decision.SCREENSHOTS_OFF, decide(screenshots = false))
        assertEquals(Decision.DO, decide(action = Action.LOCK, locked = true, awake = false, screenshots = false))
    }

    @Test
    fun `apps are listed with their own switch, no service needed`() {
        assertEquals(Action.APPS, Action.parse("apps"))
        assertEquals(Decision.DO, decide(action = Action.APPS, on = false, service = false, awake = false, sdk = 21))
        assertEquals(Decision.LOCKED, decide(action = Action.APPS, locked = true))
        assertEquals(Decision.OFF, decide(action = Action.APPS, appsOn = false))
        assertEquals(Decision.NOT_OWN, decide(action = Action.APPS, own = false))
        assertEquals(Decision.TOO_MANY, decide(action = Action.APPS, withinBudget = false))
    }

    @Test
    fun `an app is opened on an unlocked phone, awake, through the service`() {
        assertEquals(Action.OPEN, Action.parse("open"))
        assertEquals(Decision.DO, decide(action = Action.OPEN, on = false, screenshots = false))
        assertEquals(Decision.OFF, decide(action = Action.OPEN, appsOn = false))
        assertEquals("\"Tap to open\" then", Decision.DO, decide(action = Action.OPEN, service = false))
        assertEquals(Decision.NOT_LISTED, decide(action = Action.OPEN, listed = false))
        // Without the service nothing can wake the phone or swipe its lock away.
        assertEquals(Decision.LOCKED, decide(action = Action.OPEN, locked = true, service = false, secureLock = false))
        assertEquals(Decision.ASLEEP, decide(action = Action.OPEN, awake = false, service = false))
    }

    /** Hands-free: a lock that guards nothing is passed through the service, a secure one never. */
    @Test
    fun `an open passes a lock that guards nothing and never a secure one`() {
        // A secure lock (or one not known to be anything else) is refused, awake or not.
        assertEquals(Decision.LOCKED_SECURE, decide(action = Action.OPEN, locked = true))
        assertEquals(Decision.LOCKED_SECURE, decide(action = Action.OPEN, locked = true, awake = false))
        // A swipe-only or trusted lock, with the service: done (it is dismissed first).
        assertEquals(Decision.DO, decide(action = Action.OPEN, locked = true, secureLock = false))
        assertEquals(Decision.DO, decide(action = Action.OPEN, locked = true, awake = false, secureLock = false))
        // A screen that is only off is woken, with the service.
        assertEquals(Decision.DO, decide(action = Action.OPEN, awake = false))
        // The switch and the computer are still checked first, and the list still needs an unlocked phone.
        assertEquals(Decision.OFF, decide(action = Action.OPEN, locked = true, appsOn = false))
        assertEquals(Decision.NOT_OWN, decide(action = Action.OPEN, locked = true, own = false))
        assertEquals(Decision.LOCKED, decide(action = Action.APPS, locked = true, secureLock = false))
    }

    /** P10: the contacts go with their switch and Android's leave, to the own computer, never locked or not. */
    @org.junit.Test
    fun contactsGoWithTheirSwitchAndLeave() {
        fun contacts(on: Boolean = true, own: Boolean = true, permitted: Boolean = true, budget: Boolean = true) =
            PhoneActionRule.decide(
                Action.CONTACTS,
                on = false,
                own = own,
                service = false,
                sdk = 21,
                locked = true,
                awake = false,
                screenshots = false,
                withinBudget = budget,
                contactsOn = on,
                contactsPermitted = permitted,
            )
        assertEquals(Decision.DO, contacts())
        assertEquals(Decision.OFF, contacts(on = false))
        assertEquals(Decision.NOT_OWN, contacts(own = false))
        assertEquals(Decision.NO_PERMISSION, contacts(permitted = false))
        assertEquals(Decision.TOO_MANY, contacts(budget = false))
    }

    /** An offered window needs its switch and the phone's own computer; no service, and a locked phone may hear of it. */
    @Test
    fun anOfferedWindowNeedsItsSwitchAndTheOwnComputer() {
        fun decide(on: Boolean, own: Boolean = true, budget: Boolean = true) = PhoneActionRule.decide(
            action = PhoneActionRule.Action.WINDOW,
            on = false,
            own = own,
            service = false,
            sdk = 26,
            locked = true,
            awake = false,
            screenshots = false,
            withinBudget = budget,
            windowsOn = on,
        )
        assertEquals(PhoneActionRule.Decision.DO, decide(on = true))
        assertEquals(PhoneActionRule.Decision.OFF, decide(on = false))
        assertEquals(PhoneActionRule.Decision.NOT_OWN, decide(on = true, own = false))
        assertEquals(PhoneActionRule.Decision.TOO_MANY, decide(on = true, budget = false))
        assertEquals(PhoneActionRule.Action.WINDOW, PhoneActionRule.Action.parse("window"))
    }

    /** A tapped offer is for its own computer's session, and only one that starts soon. */
    @Test
    fun aTappedWindowIsForTheSessionThatFollows() {
        val tapped = WindowOffers.Wanted("a", "0x1", at = 1_000)
        assertEquals("0x1", WindowOffers.of(tapped, "a", 5_000))
        assertEquals(null, WindowOffers.of(tapped, "b", 5_000))
        assertEquals(null, WindowOffers.of(tapped, "a", 1_000 + 121_000))
        assertEquals(null, WindowOffers.of(null, "a", 5_000))
    }

    /** A session left before it showed its window takes the offer with it, but not one tapped since. */
    @Test
    fun anOfferEndsWithItsSession() {
        val tapped = WindowOffers.Wanted("a", "0x1", at = 1_000)
        WindowOffers.wanted = tapped
        WindowOffers.leave(null)
        assertEquals(tapped, WindowOffers.wanted)
        val newer = tapped.copy(window = "0x2")
        WindowOffers.wanted = newer
        WindowOffers.leave(tapped)
        assertEquals(newer, WindowOffers.wanted)
        WindowOffers.leave(newer)
        assertEquals(null, WindowOffers.wanted)
    }
}
