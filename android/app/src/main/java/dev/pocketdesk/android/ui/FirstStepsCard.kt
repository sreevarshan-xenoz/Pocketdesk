package dev.pocketdesk.android.ui

import androidx.compose.foundation.layout.Arrangement
import androidx.compose.foundation.layout.Column
import androidx.compose.foundation.layout.ExperimentalLayoutApi
import androidx.compose.foundation.layout.FlowRow
import androidx.compose.foundation.layout.Row
import androidx.compose.foundation.layout.fillMaxWidth
import androidx.compose.foundation.layout.padding
import androidx.compose.foundation.layout.size
import androidx.compose.foundation.shape.CircleShape
import androidx.compose.material3.Button
import androidx.compose.material3.Card
import androidx.compose.material3.MaterialTheme
import androidx.compose.material3.Surface
import androidx.compose.material3.Text
import androidx.compose.material3.TextButton
import androidx.compose.runtime.Composable
import androidx.compose.ui.Alignment
import androidx.compose.ui.Modifier
import androidx.compose.ui.res.stringResource
import androidx.compose.ui.semantics.semantics
import androidx.compose.ui.text.style.TextAlign
import androidx.compose.ui.unit.dp
import dev.pocketdesk.android.R

/**
 * The first steps with [computer], those [done] ticked and the next one's
 * button; once all are, the way to what else there is.
 */
@OptIn(ExperimentalLayoutApi::class)
@Composable
internal fun FirstStepsCard(
    computer: String,
    /** Not yet when its address was typed: connecting asks for the PIN. */
    paired: Boolean,
    done: Set<FirstSteps.Step>,
    onConnect: () -> Unit,
    onSendFile: () -> Unit,
    onFeatures: () -> Unit,
    onClose: () -> Unit,
) {
    val next = FirstSteps.next(done)
    Card(modifier = Modifier.fillMaxWidth()) {
        Column(Modifier.padding(horizontal = 16.dp, vertical = 12.dp), verticalArrangement = Arrangement.spacedBy(8.dp)) {
            Text(
                stringResource(if (next == null) R.string.first_steps_done else R.string.first_steps),
                style = MaterialTheme.typography.titleMedium,
                modifier = Modifier.titled(),
            )
            NumberedStep(
                1,
                stringResource(if (paired) R.string.first_steps_paired else R.string.first_steps_pair, computer),
                done = paired,
            )
            NumberedStep(2, stringResource(R.string.first_steps_screen), done = FirstSteps.Step.SCREEN in done)
            NumberedStep(3, stringResource(R.string.first_steps_file), done = FirstSteps.Step.FILE in done)
            if (next == FirstSteps.Step.FILE) {
                Text(
                    stringResource(R.string.first_steps_share),
                    style = MaterialTheme.typography.bodySmall,
                    color = MaterialTheme.colorScheme.onSurfaceVariant,
                )
            }
            FlowRow(Modifier.fillMaxWidth(), horizontalArrangement = Arrangement.spacedBy(8.dp, Alignment.End)) {
                TextButton(onClick = onClose) {
                    Text(stringResource(if (next == null) R.string.first_steps_close else R.string.first_steps_skip))
                }
                when (next) {
                    FirstSteps.Step.SCREEN -> Button(onClick = onConnect) { Text(stringResource(R.string.connect)) }
                    FirstSteps.Step.FILE -> Button(onClick = onSendFile) { Text(stringResource(R.string.first_steps_send)) }
                    null -> Button(onClick = onFeatures) { Text(stringResource(R.string.features_title)) }
                }
            }
        }
    }
}

/** A step: its number, or a tick once it is [done], and what it is. */
@Composable
internal fun NumberedStep(number: Int, text: String, done: Boolean = false) {
    Row(
        Modifier.fillMaxWidth().semantics(mergeDescendants = true) {},
        horizontalArrangement = Arrangement.spacedBy(12.dp),
        verticalAlignment = Alignment.CenterVertically,
    ) {
        val colors = MaterialTheme.colorScheme
        Surface(
            shape = CircleShape,
            color = if (done) colors.primary else colors.secondaryContainer,
            contentColor = if (done) colors.onPrimary else colors.onSecondaryContainer,
        ) {
            if (done) {
                LlIcon(LlIcons.Check, stringResource(R.string.first_steps_is_done), Modifier.padding(5.dp), size = 18.dp)
            } else {
                Text(
                    number.toString(),
                    style = MaterialTheme.typography.labelLarge,
                    textAlign = TextAlign.Center,
                    modifier = Modifier.size(28.dp).padding(top = 4.dp),
                )
            }
        }
        Text(text, style = MaterialTheme.typography.bodyLarge, modifier = Modifier.weight(1f))
    }
}
