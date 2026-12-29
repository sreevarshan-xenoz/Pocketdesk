package dev.pocketdesk.android.nfc

import android.content.ComponentName
import android.content.Context
import android.content.pm.PackageManager
import androidx.core.content.edit
import dev.pocketdesk.android.HostStore
import dev.pocketdesk.android.shortcuts.ShortcutPlan

/** The tags this phone wrote. Android hands tags to the app only while there is one. */
object TagStore {
    private const val FILE = "nfc_tags"
    private const val KEY = "tags"

    private fun prefs(ctx: Context) = ctx.getSharedPreferences(FILE, Context.MODE_PRIVATE)

    fun tags(ctx: Context): List<NfcTag> = NfcTags.read(prefs(ctx).getString(KEY, null))

    fun add(ctx: Context, tag: NfcTag) = save(ctx, tags(ctx).filterNot { it.id == tag.id } + tag)

    fun remove(ctx: Context, id: String) = save(ctx, tags(ctx).filterNot { it.id == id })

    /** [tag] was written at [address] before the phone and the computer were paired: it follows the computer now. */
    fun follow(ctx: Context, tag: NfcTag, address: String) {
        if (tag.pairedId != null) return
        val paired = HostStore.pairedDesktopId(ctx, address) ?: return
        save(ctx, tags(ctx).map { if (it.id == tag.id) it.copy(pairedId = paired) else it })
    }

    /** The saved computer [tag] is for, or null when it was removed. */
    fun host(ctx: Context, tag: NfcTag): HostStore.Host? =
        ShortcutPlan.savedHost(tag.address, HostStore.hosts(ctx), tag.pairedId) { HostStore.pairedDesktopId(ctx, it) }

    /** A computer was removed: its tags do nothing more. */
    fun forgetRemoved(ctx: Context) {
        val all = tags(ctx)
        val left = all.filter { host(ctx, it) != null }
        if (left.size != all.size) save(ctx, left)
    }

    private fun save(ctx: Context, tags: List<NfcTag>) {
        prefs(ctx).edit { putString(KEY, NfcTags.write(tags)) }
        ctx.packageManager.setComponentEnabledSetting(
            ComponentName(ctx, TagActivity::class.java),
            if (tags.isEmpty()) {
                PackageManager.COMPONENT_ENABLED_STATE_DEFAULT
            } else {
                PackageManager.COMPONENT_ENABLED_STATE_ENABLED
            },
            PackageManager.DONT_KILL_APP,
        )
    }
}
