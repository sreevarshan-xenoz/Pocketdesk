package dev.pocketdesk.android.ui

import androidx.compose.ui.Modifier
import androidx.compose.ui.semantics.LiveRegionMode
import androidx.compose.ui.semantics.heading
import androidx.compose.ui.semantics.liveRegion
import androidx.compose.ui.semantics.semantics

/**
 * For words that come by themselves (an answer, or why there is none):
 * TalkBack reads them as they appear, without the finger having to find them.
 */
fun Modifier.announced(): Modifier = semantics { liveRegion = LiveRegionMode.Polite }

/** For a sheet's title: TalkBack goes to it as to a heading. */
fun Modifier.titled(): Modifier = semantics { heading() }
