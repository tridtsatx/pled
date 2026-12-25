package sh.pled.rc.ui.screens

import androidx.compose.foundation.BorderStroke
import androidx.compose.foundation.layout.Arrangement
import androidx.compose.foundation.layout.Column
import androidx.compose.foundation.layout.Row
import androidx.compose.foundation.layout.Spacer
import androidx.compose.foundation.layout.fillMaxWidth
import androidx.compose.foundation.layout.height
import androidx.compose.foundation.layout.navigationBarsPadding
import androidx.compose.foundation.layout.padding
import androidx.compose.foundation.rememberScrollState
import androidx.compose.foundation.shape.RoundedCornerShape
import androidx.compose.foundation.verticalScroll
import androidx.compose.material3.ExperimentalMaterial3Api
import androidx.compose.material3.LinearProgressIndicator
import androidx.compose.material3.MaterialTheme
import androidx.compose.material3.ModalBottomSheet
import androidx.compose.material3.Surface
import androidx.compose.material3.Text
import androidx.compose.runtime.Composable
import androidx.compose.ui.Alignment
import androidx.compose.ui.Modifier
import androidx.compose.ui.text.font.FontFamily
import androidx.compose.ui.text.style.TextOverflow
import androidx.compose.ui.unit.dp
import androidx.compose.ui.unit.sp
import sh.pled.rc.data.TaskUiState
import sh.pled.rc.ui.components.EmptyStateCard
import sh.pled.rc.ui.components.PledChip
import sh.pled.rc.ui.theme.PledRadii
import sh.pled.rc.ui.theme.PledTheme

@OptIn(ExperimentalMaterial3Api::class)
@Composable
fun TasksSheet(
    tasks: List<TaskUiState>,
    onDismiss: () -> Unit,
) {
    val colors = PledTheme.colors
    ModalBottomSheet(
        onDismissRequest = onDismiss,
        containerColor = colors.raised,
        shape = RoundedCornerShape(topStart = PledRadii.Lg, topEnd = PledRadii.Lg),
        dragHandle = null,
    ) {
        Column(
            modifier = Modifier
                .fillMaxWidth()
                .verticalScroll(rememberScrollState())
                .padding(horizontal = 16.dp, vertical = 18.dp)
                .navigationBarsPadding(),
            verticalArrangement = Arrangement.spacedBy(8.dp),
        ) {
            Text("Tasks & subagents", style = MaterialTheme.typography.titleLarge, color = colors.fgStrong)
            if (tasks.isEmpty()) {
                EmptyStateCard(
                    title = "No background tasks",
                    body = "Running commands and subagent work for the attached session will appear here.",
                )
            } else {
                tasks.forEach { task ->
                    TaskCard(task)
                }
            }
        }
    }
}

@Composable
private fun TaskCard(task: TaskUiState) {
    val colors = PledTheme.colors
    val (statusFg, statusBg) = when (task.status) {
        "running" -> colors.yellow to colors.yellowSoft
        "completed" -> colors.green to colors.greenSoft
        "failed", "killed" -> colors.red to colors.redSoft
        else -> colors.fgDim to colors.surface2
    }
    Surface(
        modifier = Modifier.fillMaxWidth(),
        color = colors.surface,
        shape = RoundedCornerShape(PledRadii.Md),
        border = BorderStroke(1.dp, colors.line),
    ) {
        Column(
            modifier = Modifier.padding(10.dp),
            verticalArrangement = Arrangement.spacedBy(5.dp),
        ) {
            Row(
                modifier = Modifier.fillMaxWidth(),
                horizontalArrangement = Arrangement.SpaceBetween,
                verticalAlignment = Alignment.CenterVertically,
            ) {
                Text(
                    text = task.label.ifBlank { task.command.take(40) },
                    fontSize = 13.sp,
                    color = colors.fgStrong,
                    maxLines = 1,
                    overflow = TextOverflow.Ellipsis,
                    modifier = Modifier.weight(1f),
                )
                PledChip(
                    text = task.status,
                    fg = statusFg,
                    bg = statusBg,
                    border = statusFg.copy(alpha = 0.28f),
                    monospace = true,
                )
            }

            if (task.command.isNotBlank()) {
                Text(
                    text = task.command,
                    fontSize = 11.5.sp,
                    fontFamily = FontFamily.Monospace,
                    color = colors.fgDim,
                    maxLines = 2,
                    overflow = TextOverflow.Ellipsis,
                )
            }

            val metaParts = buildList {
                if (task.isSubagent) add("subagent: ${task.owner}") else add("owner: ${task.owner.ifBlank { "main" }}")
                if (task.backgrounded) add("background")
                task.exitCode?.let { add("exit $it") }
                if (task.warnings > 0) add("${task.warnings} warn")
                if (task.errors > 0) add("${task.errors} err")
                if (task.timedOut) add("timed out")
            }
            Text(
                text = metaParts.joinToString(" · "),
                fontSize = 11.sp,
                fontFamily = FontFamily.Monospace,
                color = colors.fgFaint,
            )

            task.percent?.let { pct ->
                Spacer(Modifier.height(2.dp))
                LinearProgressIndicator(
                    progress = { (pct / 100f).coerceIn(0f, 1f) },
                    modifier = Modifier
                        .fillMaxWidth()
                        .height(2.dp),
                    color = colors.accent,
                    trackColor = colors.line,
                )
            }

            task.progressMessage?.takeIf { it.isNotBlank() }?.let { msg ->
                Text(
                    text = msg,
                    fontSize = 12.sp,
                    color = colors.fgDim,
                )
            }
        }
    }
}
