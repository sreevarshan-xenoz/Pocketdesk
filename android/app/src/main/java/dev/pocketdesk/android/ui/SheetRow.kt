package dev.pocketdesk.android.ui

import androidx.compose.material3.ListItemColors
import androidx.compose.material3.ListItemDefaults
import androidx.compose.runtime.Composable
import androidx.compose.ui.graphics.Color

/** A row on a sheet stands on the sheet's own colour, not in a box of the page's. */
@Composable
fun onSheet(): ListItemColors = ListItemDefaults.colors(containerColor = Color.Transparent)
