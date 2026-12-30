package dev.pocketdesk.android.ui

import androidx.compose.foundation.background
import androidx.compose.foundation.border
import androidx.compose.foundation.clickable
import androidx.compose.foundation.layout.Arrangement
import androidx.compose.foundation.layout.Box
import androidx.compose.foundation.layout.ExperimentalLayoutApi
import androidx.compose.foundation.layout.FlowRow
import androidx.compose.foundation.layout.Row
import androidx.compose.foundation.layout.fillMaxWidth
import androidx.compose.foundation.layout.padding
import androidx.compose.foundation.layout.size
import androidx.compose.foundation.selection.selectable
import androidx.compose.foundation.selection.selectableGroup
import androidx.compose.foundation.selection.toggleable
import androidx.compose.foundation.shape.CircleShape
import androidx.compose.foundation.shape.RoundedCornerShape
import androidx.compose.material3.minimumInteractiveComponentSize
import androidx.compose.runtime.Composable
import androidx.compose.ui.Alignment
import androidx.compose.ui.Modifier
import androidx.compose.ui.draw.clip
import androidx.compose.ui.graphics.Color
import androidx.compose.ui.res.stringResource
import androidx.compose.ui.semantics.Role
import androidx.compose.ui.semantics.contentDescription
import androidx.compose.ui.semantics.semantics
import androidx.compose.ui.semantics.stateDescription
import androidx.compose.ui.unit.dp
import dev.pocketdesk.android.R
import dev.pocketdesk.android.stream.DrawTool

private val COLOUR_NAMES = listOf(
    R.string.draw_red,
    R.string.draw_yellow,
    R.string.draw_green,
    R.string.draw_blue,
    R.string.draw_white,
    R.string.draw_black,
)

private val WIDTH_NAMES = listOf(R.string.draw_thin, R.string.draw_medium, R.string.draw_thick)

/**
 * What a finger draws with over the computer's screen, in place of the
 * session's own buttons: its colour, its width, a line or an arrow, and
 * taking strokes away.
 */
@OptIn(ExperimentalLayoutApi::class)
@Composable
internal fun DrawBar(
    tool: DrawTool,
    onTool: (DrawTool) -> Unit,
    onUndo: () -> Unit,
    onClear: () -> Unit,
    onDone: () -> Unit,
    modifier: Modifier = Modifier,
) {
    val plate = RoundedCornerShape(24.dp)
    FlowRow(
        modifier = modifier.fillMaxWidth().padding(horizontal = 8.dp),
        horizontalArrangement = Arrangement.spacedBy(8.dp, Alignment.CenterHorizontally),
        verticalArrangement = Arrangement.spacedBy(8.dp),
    ) {
        Row(Modifier.clip(plate).chromePlate(plate).selectableGroup()) {
            COLOUR_NAMES.forEachIndexed { colour, name ->
                val chosen = tool.colour == colour
                val label = stringResource(name)
                Box(
                    Modifier
                        .size(48.dp)
                        .selectable(chosen, role = Role.RadioButton) { onTool(tool.copy(colour = colour)) }
                        .semantics { contentDescription = label }
                        .then(if (chosen) Modifier.padding(6.dp).border(2.dp, Color.White, CircleShape) else Modifier),
                    contentAlignment = Alignment.Center,
                ) {
                    Dot(colour, 24)
                }
            }
        }
        Row(Modifier.clip(plate).chromePlate(plate)) {
            val width = stringResource(R.string.draw_width)
            val now = stringResource(WIDTH_NAMES[tool.width])
            Box(
                Modifier
                    .size(48.dp)
                    .clickable(role = Role.Button) { onTool(tool.copy(width = (tool.width + 1) % DrawTool.WIDTHS)) }
                    .semantics {
                        contentDescription = width
                        stateDescription = now
                    },
                contentAlignment = Alignment.Center,
            ) {
                Dot(tool.colour, 6 + tool.width * 6)
            }
            Box(
                Modifier
                    .size(48.dp)
                    .toggleable(tool.arrow, role = Role.Switch) { onTool(tool.copy(arrow = it)) }
                    .then(if (tool.arrow) Modifier.padding(6.dp).clip(CircleShape).background(Color.White) else Modifier),
                contentAlignment = Alignment.Center,
            ) {
                LlIcon(
                    LlIcons.ArrowOut,
                    stringResource(R.string.draw_arrow),
                    tint = if (tool.arrow) Color.Black else Color.White,
                    size = 20.dp,
                )
            }
            BarButton(LlIcons.Undo, stringResource(R.string.draw_undo), onUndo)
            BarButton(LlIcons.Delete, stringResource(R.string.draw_clear), onClear)
            BarButton(LlIcons.Check, stringResource(R.string.draw_done), onDone)
        }
    }
}

/** A dot of [colour], [across] dp wide; its edge shows black on dark. */
@Composable
private fun Dot(colour: Int, across: Int) {
    Box(
        Modifier
            .size(across.dp)
            .background(Color(DrawTool.COLOURS[colour]), CircleShape)
            .border(1.dp, Color.White.copy(alpha = 0.6f), CircleShape),
    )
}

@Composable
private fun BarButton(glyph: LlGlyph, label: String, onClick: () -> Unit) {
    Box(Modifier.size(48.dp).clickable(role = Role.Button, onClick = onClick), contentAlignment = Alignment.Center) {
        LlIcon(glyph, label, tint = Color.White, size = 20.dp)
    }
}

/** A round-ended button over the desktop's picture, 48 dp to the touch. */
@Composable
internal fun ChromeButton(glyph: LlGlyph, label: String, onClick: () -> Unit) {
    val shape = RoundedCornerShape(18.dp)
    Box(
        modifier = Modifier
            .minimumInteractiveComponentSize()
            .clip(shape)
            .chromePlate(shape)
            .clickable(role = Role.Button, onClick = onClick)
            .padding(horizontal = 12.dp, vertical = 9.dp),
    ) {
        LlIcon(glyph, label, tint = Color.White, size = 16.dp)
    }
}
