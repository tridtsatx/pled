package sh.pled.rc.ui.screens

import android.content.ClipData
import android.content.ClipboardManager
import android.content.Context
import android.util.LruCache
import androidx.compose.foundation.BorderStroke
import androidx.compose.foundation.background
import androidx.compose.foundation.border
import androidx.compose.foundation.clickable
import androidx.compose.foundation.horizontalScroll
import androidx.compose.foundation.layout.Arrangement
import androidx.compose.foundation.layout.Box
import androidx.compose.foundation.layout.Column
import androidx.compose.foundation.layout.PaddingValues
import androidx.compose.foundation.layout.Row
import androidx.compose.foundation.layout.Spacer
import androidx.compose.foundation.layout.fillMaxSize
import androidx.compose.foundation.layout.fillMaxWidth
import androidx.compose.foundation.layout.height
import androidx.compose.foundation.layout.imePadding
import androidx.compose.foundation.layout.navigationBarsPadding
import androidx.compose.foundation.layout.padding
import androidx.compose.foundation.layout.size
import androidx.compose.foundation.layout.width
import androidx.compose.foundation.lazy.LazyColumn
import androidx.compose.foundation.lazy.LazyListState
import androidx.compose.foundation.lazy.itemsIndexed
import androidx.compose.foundation.lazy.rememberLazyListState
import androidx.compose.foundation.rememberScrollState
import androidx.compose.foundation.shape.RoundedCornerShape
import androidx.compose.material3.Checkbox
import androidx.compose.material3.CheckboxDefaults
import androidx.compose.material3.ExperimentalMaterial3Api
import androidx.compose.material3.HorizontalDivider
import androidx.compose.material3.Icon
import androidx.compose.material3.MaterialTheme
import androidx.compose.material3.ModalBottomSheet
import androidx.compose.material3.RadioButton
import androidx.compose.material3.RadioButtonDefaults
import androidx.compose.material3.Surface
import androidx.compose.material3.Text
import androidx.compose.material3.TextButton
import androidx.compose.runtime.Composable
import androidx.compose.runtime.LaunchedEffect
import androidx.compose.runtime.derivedStateOf
import androidx.compose.runtime.getValue
import androidx.compose.runtime.mutableStateListOf
import androidx.compose.runtime.mutableStateMapOf
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.remember
import androidx.compose.runtime.rememberCoroutineScope
import androidx.compose.runtime.setValue
import androidx.compose.runtime.snapshotFlow
import androidx.compose.ui.Alignment
import androidx.compose.ui.Modifier
import androidx.compose.ui.draw.clip
import androidx.compose.ui.draw.drawBehind
import androidx.compose.ui.geometry.Offset
import androidx.compose.ui.geometry.Size
import androidx.compose.ui.graphics.Color
import androidx.compose.ui.input.nestedscroll.NestedScrollConnection
import androidx.compose.ui.input.nestedscroll.NestedScrollSource
import androidx.compose.ui.input.nestedscroll.nestedScroll
import androidx.compose.ui.platform.LocalContext
import androidx.compose.ui.text.AnnotatedString
import androidx.compose.ui.text.SpanStyle
import androidx.compose.ui.text.buildAnnotatedString
import androidx.compose.ui.text.font.FontFamily
import androidx.compose.ui.text.font.FontStyle
import androidx.compose.ui.text.font.FontWeight
import androidx.compose.ui.text.style.TextOverflow
import androidx.compose.ui.text.withStyle
import androidx.compose.ui.unit.dp
import androidx.compose.ui.unit.sp
import kotlinx.coroutines.flow.distinctUntilChanged
import kotlinx.coroutines.launch
import sh.pled.rc.data.AuthUiState
import sh.pled.rc.data.ConnectionBadgeKind
import sh.pled.rc.data.ConnectionUiState
import sh.pled.rc.data.DiffParser
import sh.pled.rc.data.MarkdownParser
import sh.pled.rc.data.ModelUiState
import sh.pled.rc.data.PendingAttachmentUi
import sh.pled.rc.data.PermissionUiState
import sh.pled.rc.data.QuestionUiState
import sh.pled.rc.data.SessionUiState
import sh.pled.rc.data.SyntaxHighlighter
import sh.pled.rc.data.TranscriptItemUiState
import sh.pled.rc.ui.components.PledBrailleSpinner
import sh.pled.rc.ui.components.PledChip
import sh.pled.rc.ui.components.PledIconButton
import sh.pled.rc.ui.components.PledIcons
import sh.pled.rc.ui.components.PledPrimaryButton
import sh.pled.rc.ui.components.PledSecondaryButton
import sh.pled.rc.ui.components.PledTextField
import sh.pled.rc.ui.components.PledTopBar
import sh.pled.rc.ui.components.SessionMetaRow
import sh.pled.rc.ui.theme.PledPalette
import sh.pled.rc.ui.theme.PledRadii
import sh.pled.rc.ui.theme.PledTheme
import uniffi.pled_harness_remote_ffi.RcPermissionDecision

private const val MAX_PREVIEW_CHARS = 12_000
private const val MAX_PREVIEW_LINES = 180

private data class MarkdownCacheKey(
    val markdown: String,
    val isDark: Boolean,
    val codeFontScale: Float,
)

private sealed interface RenderedMarkdownBlock {
    data class Heading(val level: Int, val text: AnnotatedString) : RenderedMarkdownBlock
    data class Paragraph(val text: AnnotatedString) : RenderedMarkdownBlock
    data class BulletItem(val text: AnnotatedString) : RenderedMarkdownBlock
    data class NumberedItem(val number: String, val text: AnnotatedString) : RenderedMarkdownBlock
    data class Quote(val text: AnnotatedString) : RenderedMarkdownBlock
    data class CodeBlock(val language: String?, val code: String, val isDiff: Boolean) : RenderedMarkdownBlock
    data object Divider : RenderedMarkdownBlock
}

private data class DiffCacheKey(
    val text: String,
    val isDark: Boolean,
)

private data class CodeCacheKey(
    val code: String,
    val langHint: String?,
    val isDark: Boolean,
)

private data class ToolSummaryKey(
    val name: String,
    val title: String,
    val isBash: Boolean,
    val running: Boolean,
    val failed: Boolean,
    val isDark: Boolean,
)

private object ChatRenderCache {
    private val markdownCache = LruCache<MarkdownCacheKey, List<RenderedMarkdownBlock>>(128)
    private val diffCache = LruCache<DiffCacheKey, AnnotatedString>(64)
    private val codeCache = LruCache<CodeCacheKey, AnnotatedString>(96)
    private val toolSummaryCache = LruCache<ToolSummaryKey, AnnotatedString>(256)

    fun highlightedCode(code: String, langHint: String?, colors: PledPalette): AnnotatedString {
        val key = CodeCacheKey(code, langHint, colors.isDark)
        synchronized(codeCache) {
            codeCache.get(key)?.let { return it }
        }
        val lines = SyntaxHighlighter.tokenize(code, langHint)
        val built = buildAnnotatedString {
            lines.forEachIndexed { idx, tokens ->
                for (tok in tokens) {
                    val style = when (tok.kind) {
                        SyntaxHighlighter.TokenKind.KEYWORD -> SpanStyle(color = colors.violet)
                        SyntaxHighlighter.TokenKind.STRING -> SpanStyle(color = colors.green)
                        SyntaxHighlighter.TokenKind.NUMBER -> SpanStyle(color = colors.yellow)
                        SyntaxHighlighter.TokenKind.TYPE,
                        SyntaxHighlighter.TokenKind.PROPERTY -> SpanStyle(color = colors.cyan)
                        SyntaxHighlighter.TokenKind.FUNCTION -> SpanStyle(color = colors.fgStrong, fontWeight = FontWeight.Medium)
                        SyntaxHighlighter.TokenKind.COMMENT -> SpanStyle(color = colors.fgDim, fontStyle = FontStyle.Italic)
                        SyntaxHighlighter.TokenKind.OPERATOR -> SpanStyle(color = colors.fgDim)
                        SyntaxHighlighter.TokenKind.PLAIN -> SpanStyle(color = colors.fg)
                    }
                    withStyle(style) { append(tok.text) }
                }
                if (idx < lines.lastIndex) append('\n')
            }
        }
        synchronized(codeCache) {
            codeCache.put(key, built)
        }
        return built
    }

    fun renderedMarkdown(
        markdown: String,
        colors: PledPalette,
        codeFontScale: Float,
    ): List<RenderedMarkdownBlock> {
        val key = MarkdownCacheKey(markdown, colors.isDark, codeFontScale)
        synchronized(markdownCache) {
            markdownCache.get(key)?.let { return it }
        }
        val inlineCodeSp = (12.5f * codeFontScale).sp
        val rendered = MarkdownParser.parse(markdown).map { block ->
            when (block) {
                is MarkdownParser.Block.Heading ->
                    RenderedMarkdownBlock.Heading(block.level, buildInlineText(block.spans, colors, inlineCodeSp))
                is MarkdownParser.Block.Paragraph ->
                    RenderedMarkdownBlock.Paragraph(buildInlineText(block.spans, colors, inlineCodeSp))
                is MarkdownParser.Block.BulletItem ->
                    RenderedMarkdownBlock.BulletItem(buildInlineText(block.spans, colors, inlineCodeSp))
                is MarkdownParser.Block.NumberedItem ->
                    RenderedMarkdownBlock.NumberedItem(block.number, buildInlineText(block.spans, colors, inlineCodeSp))
                is MarkdownParser.Block.Quote ->
                    RenderedMarkdownBlock.Quote(buildInlineText(block.spans, colors, inlineCodeSp))
                is MarkdownParser.Block.Divider -> RenderedMarkdownBlock.Divider
                is MarkdownParser.Block.CodeBlock ->
                    RenderedMarkdownBlock.CodeBlock(
                        language = block.language,
                        code = block.code,
                        isDiff = DiffParser.looksLikeDiff(block.language, block.code),
                    )
            }
        }
        synchronized(markdownCache) {
            markdownCache.put(key, rendered)
        }
        return rendered
    }

    fun diffText(text: String, colors: PledPalette): AnnotatedString {
        val key = DiffCacheKey(text, colors.isDark)
        synchronized(diffCache) {
            diffCache.get(key)?.let { return it }
        }
        val built = buildAnnotatedString {
            val lines = text.lineSequence().iterator()
            var first = true
            while (lines.hasNext()) {
                if (!first) append('\n')
                first = false
                val line = lines.next()
                val kind = DiffParser.classifyLine(line)
                val (bg, fg) = when (kind) {
                    DiffParser.LineKind.ADDED -> colors.diffAdd to colors.green
                    DiffParser.LineKind.REMOVED -> colors.diffDel to colors.red
                    DiffParser.LineKind.HUNK_HEADER -> colors.surface to colors.cyan
                    DiffParser.LineKind.FILE_HEADER -> Color.Unspecified to colors.fgFaint
                    DiffParser.LineKind.CONTEXT -> Color.Unspecified to colors.fgDim
                }
                withStyle(
                    if (bg != Color.Unspecified) {
                        SpanStyle(color = fg, background = bg)
                    } else {
                        SpanStyle(color = fg)
                    },
                ) {
                    append(line.ifEmpty { " " })
                }
            }
        }
        synchronized(diffCache) {
            diffCache.put(key, built)
        }
        return built
    }

    fun toolSummary(
        name: String,
        title: String,
        isBash: Boolean,
        running: Boolean,
        failed: Boolean,
        colors: PledPalette,
    ): AnnotatedString {
        val key = ToolSummaryKey(name, title, isBash, running, failed, colors.isDark)
        synchronized(toolSummaryCache) {
            toolSummaryCache.get(key)?.let { return it }
        }
        val singleLine = buildString(title.length.coerceAtMost(240)) {
            val trimmed = title.trim()
            val limit = trimmed.length.coerceAtMost(240)
            for (i in 0 until limit) {
                val ch = trimmed[i]
                append(if (ch == '\n' || ch == '\r') ' ' else ch)
            }
        }
        val built = buildAnnotatedString {
            withStyle(SpanStyle(color = if (running) colors.fgStrong else colors.fg, fontFamily = FontFamily.Default)) {
                append(name)
            }
            if (isBash) {
                withStyle(SpanStyle(color = colors.fgFaint, fontFamily = FontFamily.Monospace)) {
                    append(" $ ")
                }
            } else if (singleLine.isNotEmpty()) {
                append(" ")
            }
            if (singleLine.isNotEmpty()) {
                withStyle(SpanStyle(color = if (failed) colors.fg else colors.fgDim, fontFamily = FontFamily.Monospace)) {
                    append(singleLine)
                }
            }
        }
        synchronized(toolSummaryCache) {
            toolSummaryCache.put(key, built)
        }
        return built
    }

    private fun buildInlineText(
        spans: List<MarkdownParser.InlineSpan>,
        colors: PledPalette,
        inlineCodeSp: androidx.compose.ui.unit.TextUnit,
    ): AnnotatedString = buildAnnotatedString {
        for (span in spans) {
            when (span) {
                is MarkdownParser.InlineSpan.Text -> append(span.value)
                is MarkdownParser.InlineSpan.Bold -> withStyle(
                    SpanStyle(fontWeight = FontWeight.SemiBold, color = colors.fgStrong),
                ) {
                    append(span.value)
                }
                is MarkdownParser.InlineSpan.Italic -> withStyle(SpanStyle(fontStyle = FontStyle.Italic)) {
                    append(span.value)
                }
                is MarkdownParser.InlineSpan.Code -> withStyle(
                    SpanStyle(
                        fontFamily = FontFamily.Monospace,
                        fontSize = inlineCodeSp,
                        background = colors.surface2,
                        color = colors.fgStrong,
                    ),
                ) {
                    append(" ")
                    append(span.value)
                    append(" ")
                }
            }
        }
    }
}

private fun truncatePreview(text: String): Pair<String, Boolean> {
    if (text.length <= MAX_PREVIEW_CHARS) {
        var newlines = 0
        for (i in text.indices) {
            if (text[i] == '\n') {
                newlines++
                if (newlines >= MAX_PREVIEW_LINES) {
                    return text.substring(0, i) to true
                }
            }
        }
        return text to false
    }
    var cut = MAX_PREVIEW_CHARS
    var newlines = 0
    for (i in 0 until cut) {
        if (text[i] == '\n') {
            newlines++
            if (newlines >= MAX_PREVIEW_LINES) {
                cut = i
                break
            }
        }
    }
    return text.substring(0, cut) to true
}

private fun formatKb(lengthChars: Int): String {
    val kb = ((lengthChars + 1023) / 1024).coerceAtLeast(1)
    return "$kb KB"
}

@OptIn(ExperimentalMaterial3Api::class)
@Composable
fun ChatScreen(
    session: SessionUiState?,
    connection: ConnectionUiState,
    transcript: List<TranscriptItemUiState>,
    hasMoreHistory: Boolean,
    isLoadingHistory: Boolean,
    isSyncingSession: Boolean = false,
    pendingPermissions: List<PermissionUiState>,
    pendingQuestions: List<QuestionUiState>,
    runningTaskCount: Int,
    turnActive: Boolean,
    composerText: String,
    pendingAttachments: List<PendingAttachmentUi>,
    models: List<ModelUiState>,
    authProviders: List<AuthUiState>,
    onOpenSidebar: () -> Unit,
    onLoadOlderHistory: () -> Unit,
    onComposerChange: (String) -> Unit,
    onSend: () -> Unit,
    onInterrupt: () -> Unit,
    onAttachUri: (android.net.Uri) -> Unit,
    onRemoveAttachment: (Int) -> Unit,
    onBranchFromHere: (TranscriptItemUiState) -> Unit,
    onBranchBeforeAndEdit: (TranscriptItemUiState) -> Unit,
    onPermissionReply: (String, RcPermissionDecision, String?) -> Unit,
    onQuestionReply: (String, List<Int>, String?, Boolean) -> Unit,
    onOpenTasks: () -> Unit,
    onOpenModePicker: () -> Unit,
    onOpenModelPicker: () -> Unit,
    onOpenEffortPicker: () -> Unit,
    onOpenAppSettings: () -> Unit,
) {
    val colors = PledTheme.colors
    val visual = PledTheme.visual
    val context = LocalContext.current
    val listState = rememberLazyListState()
    val scope = rememberCoroutineScope()
    var actionItem by remember { mutableStateOf<TranscriptItemUiState?>(null) }
    val expandedItems = remember(session?.id, visual.showThinkingExpanded) {
        mutableStateMapOf<Long, Boolean>()
    }

    val turnNumbers = remember(transcript) {
        var counter = 0
        transcript.map { item ->
            if (item.isUser) {
                counter += 1
                counter
            } else {
                counter
            }
        }
    }

    // True sticky auto-follow: stays pinned during streaming updates, only pauses
    // when the user drags up toward older messages, and re-engages at the bottom or on send.
    var autoFollow by remember(session?.id) { mutableStateOf(true) }
    val userScrollConnection = remember {
        object : NestedScrollConnection {
            override fun onPreScroll(available: Offset, source: NestedScrollSource): Offset {
                if (source == NestedScrollSource.UserInput && available.y > 0f) {
                    autoFollow = false
                }
                return Offset.Zero
            }
        }
    }

    LaunchedEffect(listState) {
        snapshotFlow { listState.isScrollInProgress to listState.canScrollForward }
            .distinctUntilChanged()
            .collect { (scrolling, canForward) ->
                if (!scrolling && !canForward) {
                    autoFollow = true
                }
            }
    }

    // Auto-paginate smoothly when the user scrolls near the top of the loaded chunk.
    LaunchedEffect(listState, session?.id, hasMoreHistory, isLoadingHistory, isSyncingSession) {
        if (!hasMoreHistory || isLoadingHistory || isSyncingSession) return@LaunchedEffect
        snapshotFlow { listState.firstVisibleItemIndex to autoFollow }
            .distinctUntilChanged()
            .collect { (firstVisible, following) ->
                if (!following && firstVisible <= 3) {
                    onLoadOlderHistory()
                }
            }
    }

    // Preserve the reader's viewport anchor when older items are prepended above it.
    var prevFirstSeq by remember(session?.id) { mutableStateOf<Long?>(null) }
    val currentFirstSeq = transcript.firstOrNull()?.seq
    LaunchedEffect(session?.id, currentFirstSeq, transcript.size) {
        val prev = prevFirstSeq
        if (prev != null && currentFirstSeq != null && currentFirstSeq < prev && !autoFollow) {
            val addedCount = transcript.indexOfFirst { it.seq == prev }
            if (addedCount > 0) {
                listState.scrollToItem(
                    index = listState.firstVisibleItemIndex + addedCount,
                    scrollOffset = listState.firstVisibleItemScrollOffset,
                )
            }
        }
        prevFirstSeq = currentFirstSeq
    }

    val lastItem = transcript.lastOrNull()
    val workingFooterCount = if (turnActive) 1 else 0
    val historyHeaderCount = if (hasMoreHistory || isLoadingHistory) 1 else 0
    val totalListItems = historyHeaderCount + transcript.size + pendingPermissions.size + pendingQuestions.size + workingFooterCount

    LaunchedEffect(
        session?.id,
        autoFollow,
        transcript.size,
        lastItem?.seq,
        lastItem?.text?.length,
        lastItem?.complete,
        lastItem?.status,
        pendingPermissions.size,
        pendingQuestions.size,
        turnActive,
    ) {
        if (autoFollow && !isLoadingHistory && totalListItems > 0) {
            listState.scrollToItem(totalListItems - 1, 1_000_000)
        }
    }

    Column(
        modifier = Modifier
            .fillMaxSize()
            .background(colors.bg)
            .navigationBarsPadding()
            .imePadding(),
    ) {
        PledTopBar(
            title = session?.displayTitle ?: "Session",
            project = session?.cwdBasename,
            subtitle = when {
                connection.kind != ConnectionBadgeKind.CONNECTED -> connection.label
                isSyncingSession -> "Syncing…"
                else -> null
            },
            leadingIcon = PledIcons.SidebarLeft,
            leadingContentDescription = "Open sidebar",
            onLeadingClick = onOpenSidebar,
            actions = {
                if (isSyncingSession) {
                    Box(
                        modifier = Modifier.padding(end = 4.dp),
                        contentAlignment = Alignment.Center,
                    ) {
                        PledBrailleSpinner(color = colors.fgDim, size = 13.dp, live = true)
                    }
                }
                Box {
                    PledIconButton(
                        icon = PledIcons.Terminal,
                        contentDescription = "Tasks",
                        onClick = onOpenTasks,
                    )
                    if (runningTaskCount > 0) {
                        Box(
                            modifier = Modifier
                                .align(Alignment.TopEnd)
                                .padding(top = 3.dp, end = 3.dp)
                                .clip(RoundedCornerShape(PledRadii.Xs))
                                .background(colors.accent)
                                .padding(horizontal = 3.dp),
                        ) {
                            Text(
                                text = runningTaskCount.toString(),
                                fontSize = 9.sp,
                                lineHeight = 11.sp,
                                fontFamily = FontFamily.Monospace,
                                fontWeight = FontWeight.Bold,
                                color = colors.onAccent,
                            )
                        }
                    }
                }
                PledIconButton(
                    icon = PledIcons.Settings,
                    contentDescription = "Settings",
                    onClick = onOpenAppSettings,
                )
            },
        )

        Box(
            modifier = Modifier
                .weight(1f)
                .fillMaxWidth()
                .nestedScroll(userScrollConnection),
        ) {
            if (transcript.isEmpty() && pendingPermissions.isEmpty() && pendingQuestions.isEmpty() && !hasMoreHistory) {
                if (isSyncingSession) {
                    Box(
                        modifier = Modifier.fillMaxSize(),
                        contentAlignment = Alignment.Center,
                    ) {
                        Row(
                            verticalAlignment = Alignment.CenterVertically,
                            horizontalArrangement = Arrangement.spacedBy(8.dp),
                        ) {
                            PledBrailleSpinner(color = colors.fgDim, size = 13.dp, live = true)
                            Text(
                                text = "Loading recent messages…",
                                fontSize = 12.5.sp,
                                fontFamily = FontFamily.Monospace,
                                color = colors.fgDim,
                            )
                        }
                    }
                } else {
                    EmptySessionSummary(
                        session = session,
                        models = models,
                        modifier = Modifier
                            .fillMaxSize()
                            .padding(horizontal = 20.dp, vertical = 28.dp),
                    )
                }
            } else {
                LazyColumn(
                    state = listState,
                    modifier = Modifier.fillMaxSize(),
                    contentPadding = PaddingValues(horizontal = 14.dp, vertical = 12.dp),
                    verticalArrangement = Arrangement.spacedBy((8f * visual.density.spacingFactor).dp),
                ) {
                    if (hasMoreHistory || isLoadingHistory) {
                        item(key = "load_older_history", contentType = "history_btn") {
                            Box(
                                modifier = Modifier
                                    .fillMaxWidth()
                                    .padding(bottom = 4.dp),
                                contentAlignment = Alignment.Center,
                            ) {
                                PledSecondaryButton(
                                    text = if (isLoadingHistory) "Loading…" else "Load older history",
                                    compact = true,
                                    height = 30.dp,
                                    enabled = !isLoadingHistory,
                                    onClick = onLoadOlderHistory,
                                )
                            }
                        }
                    }

                    itemsIndexed(
                        items = transcript,
                        key = { _, item -> item.seq },
                        contentType = { _, item -> item.kind },
                    ) { index, item ->
                        val defaultExpanded = when {
                            item.isReasoning -> visual.showThinkingExpanded
                            item.isToolCall -> item.status == "error"
                            else -> false
                        }
                        val isExpanded = expandedItems[item.seq] ?: defaultExpanded
                        TranscriptItemView(
                            item = item,
                            turnNumber = if (item.isUser) turnNumbers.getOrElse(index) { 0 } else 0,
                            expanded = isExpanded,
                            onToggleExpanded = { expandedItems[item.seq] = !isExpanded },
                            onCopyText = { text -> copyToClipboard(context, text) },
                            onBranchFromHere = { onBranchFromHere(item) },
                            onBranchBeforeAndEdit = { onBranchBeforeAndEdit(item) },
                            onOpenActions = { actionItem = item },
                        )
                    }

                    itemsIndexed(
                        items = pendingPermissions,
                        key = { _, perm -> "perm-${perm.id}" },
                        contentType = { _, _ -> "permission" },
                    ) { _, perm ->
                        PermissionCard(
                            permission = perm,
                            onReply = { decision, reason -> onPermissionReply(perm.id, decision, reason) },
                        )
                    }

                    itemsIndexed(
                        items = pendingQuestions,
                        key = { _, q -> "question-${q.id}" },
                        contentType = { _, _ -> "question" },
                    ) { _, question ->
                        QuestionCard(
                            question = question,
                            onReply = { selected, freeText, cancelled ->
                                onQuestionReply(question.id, selected, freeText, cancelled)
                            },
                        )
                    }

                    if (turnActive) {
                        item(key = "working-indicator", contentType = "working") {
                            Row(
                                modifier = Modifier
                                    .fillMaxWidth()
                                    .padding(horizontal = 4.dp, vertical = 4.dp),
                                verticalAlignment = Alignment.CenterVertically,
                                horizontalArrangement = Arrangement.spacedBy(8.dp),
                            ) {
                                PledBrailleSpinner(color = colors.fgDim, size = 12.dp, live = true)
                                Text(
                                    text = "Working…",
                                    fontSize = 11.5.sp,
                                    fontFamily = FontFamily.Monospace,
                                    color = colors.fgDim,
                                )
                            }
                        }
                    }
                }
            }

            // Floating "↓ New output" pill isolated behind derivedStateOf so scroll position
            // never invalidates the parent ChatScreen scope.
            JumpToBottomPill(
                listState = listState,
                autoFollow = autoFollow,
                hasItems = transcript.isNotEmpty(),
                onJump = {
                    autoFollow = true
                    scope.launch {
                        val last = (totalListItems - 1).coerceAtLeast(0)
                        listState.animateScrollToItem(last, 1_000_000)
                    }
                },
                modifier = Modifier
                    .align(Alignment.BottomCenter)
                    .padding(bottom = 10.dp),
            )
        }

        // Unified Pled Harness composer box (no hard divider — air around the card like desktop!)
        ComposerBar(
            text = composerText,
            session = session,
            models = models,
            pendingAttachments = pendingAttachments,
            turnActive = turnActive,
            onTextChange = onComposerChange,
            onSend = {
                autoFollow = true
                onSend()
            },
            onInterrupt = onInterrupt,
            onAttachUri = onAttachUri,
            onRemoveAttachment = onRemoveAttachment,
            onOpenModePicker = onOpenModePicker,
            onOpenModelPicker = onOpenModelPicker,
            onOpenEffortPicker = onOpenEffortPicker,
        )
    }

    actionItem?.let { item ->
        ModalBottomSheet(
            onDismissRequest = { actionItem = null },
            containerColor = colors.raised,
            shape = RoundedCornerShape(topStart = PledRadii.Lg, topEnd = PledRadii.Lg),
            dragHandle = null,
        ) {
            Column(
                modifier = Modifier
                    .fillMaxWidth()
                    .padding(horizontal = 16.dp, vertical = 18.dp)
                    .navigationBarsPadding(),
                verticalArrangement = Arrangement.spacedBy(6.dp),
            ) {
                Text(
                    text = "Message #${item.seq}",
                    style = MaterialTheme.typography.titleMedium,
                    color = colors.fgStrong,
                )
                HorizontalDivider(thickness = 1.dp, color = colors.line)

                MessageActionRow(
                    icon = PledIcons.Copy,
                    title = "Copy",
                    subtitle = "Copy message text to clipboard",
                    onClick = {
                        copyToClipboard(context, item.text)
                        actionItem = null
                    },
                )
                MessageActionRow(
                    icon = PledIcons.Branch,
                    title = "Branch from here",
                    subtitle = "Clone session including this item",
                    onClick = {
                        val target = item
                        actionItem = null
                        onBranchFromHere(target)
                    },
                )
                if (item.isUser) {
                    MessageActionRow(
                        icon = PledIcons.Branch,
                        title = "Branch before & edit",
                        subtitle = "Clone before this message and prefill composer",
                        onClick = {
                            val target = item
                            actionItem = null
                            onBranchBeforeAndEdit(target)
                        },
                    )
                }
            }
        }
    }
}

@Composable
private fun EmptySessionSummary(
    session: SessionUiState?,
    models: List<ModelUiState>,
    modifier: Modifier = Modifier,
) {
    val colors = PledTheme.colors
    Column(
        modifier = modifier,
        verticalArrangement = Arrangement.Center,
    ) {
        Text(
            text = session?.cwdBasename?.ifBlank { "New session" } ?: "New session",
            fontSize = 18.sp,
            fontWeight = FontWeight.SemiBold,
            color = colors.fgStrong,
        )
        session?.cwd?.takeIf { it.isNotBlank() }?.let { cwd ->
            Spacer(Modifier.height(4.dp))
            Text(
                text = cwd,
                fontSize = 12.sp,
                fontFamily = FontFamily.Monospace,
                color = colors.fgFaint,
                maxLines = 2,
                overflow = TextOverflow.Ellipsis,
            )
        }
        Spacer(Modifier.height(12.dp))
        if (session != null && (!session.gitBranch.isNullOrBlank() || session.model.isNotBlank() || session.effort.isNotBlank() || session.mode.isNotBlank())) {
            Surface(
                color = colors.surface,
                shape = RoundedCornerShape(PledRadii.Sm),
                border = BorderStroke(1.dp, colors.line),
            ) {
                SessionMetaRow(
                    session = session,
                    models = models,
                    modifier = Modifier.padding(horizontal = 8.dp, vertical = 4.dp),
                )
            }
        }
        Spacer(Modifier.height(16.dp))
        Text(
            text = "Send a message to start this session.",
            fontSize = 12.5.sp,
            color = colors.fgFaint,
        )
    }
}

@Composable
private fun MessageActionRow(
    icon: androidx.compose.ui.graphics.vector.ImageVector,
    title: String,
    subtitle: String,
    onClick: () -> Unit,
) {
    val colors = PledTheme.colors
    Row(
        modifier = Modifier
            .fillMaxWidth()
            .clip(RoundedCornerShape(PledRadii.Md))
            .background(colors.surface)
            .clickable(onClick = onClick)
            .padding(horizontal = 12.dp, vertical = 10.dp),
        verticalAlignment = Alignment.CenterVertically,
        horizontalArrangement = Arrangement.spacedBy(10.dp),
    ) {
        Icon(icon, contentDescription = null, tint = colors.fgDim, modifier = Modifier.size(16.dp))
        Column {
            Text(title, fontSize = 13.5.sp, fontWeight = FontWeight.Medium, color = colors.fgStrong)
            Text(subtitle, fontSize = 12.sp, color = colors.fgDim)
        }
    }
}

@Composable
private fun JumpToBottomPill(
    listState: LazyListState,
    autoFollow: Boolean,
    hasItems: Boolean,
    onJump: () -> Unit,
    modifier: Modifier = Modifier,
) {
    val show by remember(listState, autoFollow, hasItems) {
        derivedStateOf { !autoFollow && hasItems && listState.canScrollForward }
    }
    if (!show) return
    val colors = PledTheme.colors
    Row(
        modifier = modifier
            .clip(PledRadii.ShapeMd)
            .background(colors.accent)
            .clickable(onClick = onJump)
            .padding(horizontal = 10.dp, vertical = 5.dp),
        verticalAlignment = Alignment.CenterVertically,
        horizontalArrangement = Arrangement.spacedBy(4.dp),
    ) {
        Icon(
            imageVector = PledIcons.ArrowDown,
            contentDescription = null,
            tint = colors.onAccent,
            modifier = Modifier.size(13.dp),
        )
        Text(
            text = "New output",
            fontSize = 11.5.sp,
            fontWeight = FontWeight.Medium,
            color = colors.onAccent,
        )
    }
}

@Composable
private fun TranscriptItemView(
    item: TranscriptItemUiState,
    turnNumber: Int,
    expanded: Boolean,
    onToggleExpanded: () -> Unit,
    onCopyText: (String) -> Unit,
    onBranchFromHere: () -> Unit,
    onBranchBeforeAndEdit: () -> Unit,
    onOpenActions: () -> Unit,
) {
    val colors = PledTheme.colors
    when {
        item.isUser -> UserCell(
            item = item,
            turnNumber = turnNumber,
            onBranchFromHere = onBranchFromHere,
            onBranchBeforeAndEdit = onBranchBeforeAndEdit,
            onOpenActions = onOpenActions,
        )
        item.isReasoning -> ThinkingRow(
            item = item,
            expanded = expanded,
            onToggleExpanded = onToggleExpanded,
        )
        item.isToolCall -> ToolRowView(
            itemSeq = item.seq,
            name = item.toolName ?: "Tool",
            title = item.title?.takeIf { it.isNotBlank() } ?: item.toolName ?: "tool",
            isBash = item.toolName.equals("bash", ignoreCase = true) || item.toolName.equals("shell", ignoreCase = true),
            status = item.status,
            exitCode = item.exitCode,
            durationMs = item.durationMs,
            body = item.text,
            expanded = expanded,
            onToggleExpanded = onToggleExpanded,
            onCopy = { onCopyText(item.text) },
            onOpenActions = onOpenActions,
        )
        item.isBashCommand -> ToolRowView(
            itemSeq = item.seq,
            name = "Bash",
            title = item.title?.takeIf { it.isNotBlank() } ?: item.text.lineSequence().firstOrNull().orEmpty().ifBlank { "command" },
            isBash = true,
            status = if ((item.exitCode ?: 0) == 0) "ok" else "error",
            exitCode = item.exitCode,
            durationMs = item.durationMs,
            body = item.text,
            expanded = expanded,
            onToggleExpanded = onToggleExpanded,
            onCopy = { onCopyText(item.text) },
            onOpenActions = onOpenActions,
        )
        item.kind == "notice" -> Row(
            modifier = Modifier
                .fillMaxWidth()
                .padding(horizontal = 4.dp, vertical = 2.dp),
            verticalAlignment = Alignment.Top,
            horizontalArrangement = Arrangement.spacedBy(8.dp),
        ) {
            Box(
                modifier = Modifier
                    .width(2.dp)
                    .height(14.dp)
                    .background(colors.lineStrong),
            )
            Text(
                text = item.text,
                fontSize = 12.sp,
                color = colors.fgDim,
                modifier = Modifier.weight(1f),
            )
        }
        else -> AssistantCell(
            item = item,
            onCopy = onCopyText,
            onBranchFromHere = onBranchFromHere,
            onOpenActions = onOpenActions,
        )
    }
}

/**
 * Matches `crates/pled-harness-gui/src/transcript/cells.rs:65-122`:
 * full-width `surface` (`#1A1A1A`) block, NO border, `PledRadii.Md`, faint `Turn N` footer
 * with quiet inline branch/edit controls.
 */
@Composable
private fun UserCell(
    item: TranscriptItemUiState,
    turnNumber: Int,
    onBranchFromHere: () -> Unit,
    onBranchBeforeAndEdit: () -> Unit,
    onOpenActions: () -> Unit,
) {
    val colors = PledTheme.colors
    val visual = PledTheme.visual
    val factor = visual.density.spacingFactor
    Column(
        modifier = Modifier
            .fillMaxWidth()
            .clip(RoundedCornerShape(PledRadii.Md))
            .background(colors.surface)
            .clickable(onClick = onOpenActions)
            .padding(
                start = 14.dp,
                end = 14.dp,
                top = (11f * factor).dp,
                bottom = (8f * factor).dp,
            ),
        verticalArrangement = Arrangement.spacedBy((6f * factor).dp),
    ) {
        Text(
            text = item.text,
            fontSize = 14.sp,
            lineHeight = 21.sp,
            color = colors.fgStrong,
        )
        Row(
            modifier = Modifier.fillMaxWidth(),
            verticalAlignment = Alignment.CenterVertically,
            horizontalArrangement = Arrangement.SpaceBetween,
        ) {
            Text(
                text = if (turnNumber > 0) "Turn $turnNumber" else "User",
                fontSize = 11.sp,
                color = colors.fgFaint,
            )
            Row(horizontalArrangement = Arrangement.spacedBy(10.dp)) {
                InlineMetaAction(icon = PledIcons.Branch, label = "Branch", onClick = onBranchFromHere)
                InlineMetaAction(label = "Edit", onClick = onBranchBeforeAndEdit)
            }
        }
    }
}

@Composable
private fun InlineMetaAction(
    icon: androidx.compose.ui.graphics.vector.ImageVector? = null,
    label: String,
    onClick: () -> Unit,
) {
    val colors = PledTheme.colors
    Row(
        modifier = Modifier
            .clip(RoundedCornerShape(PledRadii.Sm))
            .clickable(onClick = onClick)
            .padding(horizontal = 4.dp, vertical = 1.dp),
        verticalAlignment = Alignment.CenterVertically,
        horizontalArrangement = Arrangement.spacedBy(4.dp),
    ) {
        if (icon != null) {
            Icon(icon, contentDescription = null, tint = colors.fgFaint, modifier = Modifier.size(11.dp))
        }
        Text(label, fontSize = 11.sp, color = colors.fgFaint)
    }
}

/**
 * Bare assistant prose directly on `bg` (`#161616`) — zero card/bubble.
 */
@Composable
private fun AssistantCell(
    item: TranscriptItemUiState,
    onCopy: (String) -> Unit,
    onBranchFromHere: () -> Unit,
    onOpenActions: () -> Unit,
) {
    val colors = PledTheme.colors
    Column(
        modifier = Modifier
            .fillMaxWidth()
            .padding(horizontal = 2.dp, vertical = 2.dp),
        verticalArrangement = Arrangement.spacedBy(6.dp),
    ) {
        if (item.kind == "agent_message") {
            Text(
                text = item.title ?: "Subagent",
                fontSize = 11.5.sp,
                fontFamily = FontFamily.Monospace,
                color = colors.fgDim,
            )
        }
        MarkdownContent(
            markdown = item.text,
            onCopyCode = onCopy,
        )
        if (item.complete && item.text.isNotBlank()) {
            Row(
                verticalAlignment = Alignment.CenterVertically,
                horizontalArrangement = Arrangement.spacedBy(10.dp),
            ) {
                InlineMetaAction(icon = PledIcons.Copy, label = "Copy", onClick = { onCopy(item.text) })
                InlineMetaAction(icon = PledIcons.Branch, label = "Branch", onClick = onBranchFromHere)
                InlineMetaAction(icon = PledIcons.MoreHoriz, label = "More", onClick = onOpenActions)
            }
        }
    }
}

/**
 * Bare collapsible thinking row matching `crates/pled-harness-gui/src/transcript/thinking.rs`:
 * `> Thought` with `2dp lineStrong` left accent bar when expanded.
 */
@Composable
private fun ThinkingRow(
    item: TranscriptItemUiState,
    expanded: Boolean,
    onToggleExpanded: () -> Unit,
) {
    val colors = PledTheme.colors

    Column(modifier = Modifier.fillMaxWidth()) {
        Row(
            modifier = Modifier
                .fillMaxWidth()
                .height(26.dp)
                .clip(PledRadii.ShapeSm)
                .clickable(onClick = onToggleExpanded)
                .padding(horizontal = 4.dp),
            verticalAlignment = Alignment.CenterVertically,
            horizontalArrangement = Arrangement.spacedBy(6.dp),
        ) {
            Icon(
                imageVector = if (expanded) PledIcons.ChevronDown else PledIcons.ChevronRight,
                contentDescription = if (expanded) "Collapse" else "Expand",
                tint = colors.fgFaint,
                modifier = Modifier.size(12.dp),
            )
            if (!item.complete) {
                PledBrailleSpinner(color = colors.fgDim, size = 12.dp, live = true)
            }
            val label = when {
                !item.complete -> "Thinking…"
                item.durationMs != null && item.durationMs >= 1000L -> "Thought for ${formatDuration(item.durationMs)}"
                else -> "Thought"
            }
            Text(
                text = label,
                fontSize = 12.sp,
                color = colors.fgDim,
            )
        }

        if (expanded && item.text.isNotBlank()) {
            val barColor = colors.lineStrong
            Text(
                text = item.text,
                fontSize = 12.5.sp,
                lineHeight = 18.sp,
                color = colors.fgDim,
                modifier = Modifier
                    .fillMaxWidth()
                    .padding(start = 10.dp, top = 4.dp, bottom = 4.dp, end = 4.dp)
                    .drawBehind {
                        drawRect(
                            color = barColor,
                            topLeft = Offset.Zero,
                            size = Size(2.dp.toPx(), size.height),
                        )
                    }
                    .padding(start = 12.dp),
            )
        }
    }
}

/**
 * Single-line Pled Harness tool row matching `crates/pled-harness-gui/src/transcript/tools/tool_row.rs`:
 * `> [icon] Bash $ cmd...  3.2s ✓` (or red bordered `exit N` chip on non-zero exit).
 */
@Composable
private fun ToolRowView(
    itemSeq: Long,
    name: String,
    title: String,
    isBash: Boolean,
    status: String?,
    exitCode: Int?,
    durationMs: Long?,
    body: String,
    expanded: Boolean,
    onToggleExpanded: () -> Unit,
    onCopy: () -> Unit,
    onOpenActions: () -> Unit,
) {
    val colors = PledTheme.colors
    val visual = PledTheme.visual
    val failed = status == "error" || status == "denied" || (exitCode != null && exitCode != 0)
    val running = status == "running" || status == "backgrounded"
    val iconColor = if (failed) colors.red else colors.fgDim
    val summary = remember(name, title, isBash, running, failed, colors.isDark) {
        ChatRenderCache.toolSummary(name, title, isBash, running, failed, colors)
    }

    Column(modifier = Modifier.fillMaxWidth()) {
        Row(
            modifier = Modifier
                .fillMaxWidth()
                .height(30.dp)
                .clip(PledRadii.ShapeSm)
                .background(if (expanded) colors.hover else Color.Transparent)
                .clickable(onClick = onToggleExpanded)
                .padding(horizontal = 4.dp),
            verticalAlignment = Alignment.CenterVertically,
            horizontalArrangement = Arrangement.spacedBy(6.dp),
        ) {
            Icon(
                imageVector = if (expanded) PledIcons.ChevronDown else PledIcons.ChevronRight,
                contentDescription = if (expanded) "Collapse" else "Expand",
                tint = colors.fgFaint,
                modifier = Modifier.size(12.dp),
            )
            Icon(
                imageVector = if (isBash) PledIcons.Terminal else PledIcons.ToolGlyph,
                contentDescription = null,
                tint = iconColor,
                modifier = Modifier.size(13.dp),
            )
            Text(
                text = summary,
                fontSize = 12.sp,
                maxLines = 1,
                overflow = TextOverflow.Ellipsis,
                modifier = Modifier.weight(1f),
            )

            // Right cluster: optional red `exit N` chip, tabular duration, status glyph
            if (exitCode != null && exitCode != 0) {
                PledChip(
                    text = "exit $exitCode",
                    fg = colors.red,
                    bg = colors.redSoft,
                    border = colors.red.copy(alpha = 0.40f),
                    monospace = true,
                )
            }
            if (durationMs != null && durationMs > 0L) {
                Text(
                    text = formatDuration(durationMs),
                    fontSize = 11.sp,
                    fontFamily = FontFamily.Monospace,
                    color = colors.fgFaint,
                )
            }
            when {
                running -> PledBrailleSpinner(color = colors.fgDim, size = 12.dp, live = true)
                failed -> Icon(
                    imageVector = PledIcons.CloseX,
                    contentDescription = "Failed",
                    tint = colors.red,
                    modifier = Modifier.size(13.dp),
                )
                status == "ok" -> Icon(
                    imageVector = PledIcons.Check,
                    contentDescription = "Succeeded",
                    tint = colors.green,
                    modifier = Modifier.size(13.dp),
                )
            }
        }

        if (expanded && body.isNotBlank()) {
            val isDiff = remember(body) { DiffParser.looksLikeDiff(null, body) }
            var showFull by remember(itemSeq) { mutableStateOf(false) }
            val (displayText, truncated) = remember(body, showFull) {
                if (showFull) body to false else truncatePreview(body)
            }
            Column(
                modifier = Modifier
                    .fillMaxWidth()
                    .padding(top = 3.dp)
                    .clip(PledRadii.ShapeMd)
                    .background(colors.bgSide)
                    .border(1.dp, colors.line, PledRadii.ShapeMd),
            ) {
                Row(
                    modifier = Modifier
                        .fillMaxWidth()
                        .height(28.dp)
                        .background(colors.surface)
                        .padding(horizontal = 8.dp),
                    verticalAlignment = Alignment.CenterVertically,
                    horizontalArrangement = Arrangement.SpaceBetween,
                ) {
                    Text(
                        text = if (isBash) "output" else name.lowercase(),
                        fontSize = 11.sp,
                        fontFamily = FontFamily.Monospace,
                        color = colors.fgFaint,
                    )
                    Row(horizontalArrangement = Arrangement.spacedBy(8.dp), verticalAlignment = Alignment.CenterVertically) {
                        InlineMetaAction(icon = PledIcons.Copy, label = "Copy", onClick = onCopy)
                        PledIconButton(
                            icon = PledIcons.MoreHoriz,
                            contentDescription = "Item actions",
                            onClick = onOpenActions,
                            size = 22.dp,
                            iconSize = 13.dp,
                            tint = colors.fgFaint,
                        )
                    }
                }
                HorizontalDivider(thickness = 1.dp, color = colors.line)
                if (isDiff) {
                    DiffBlock(displayText, modifier = Modifier.padding(vertical = 4.dp))
                } else {
                    val outSp = (12f * visual.codeFontScale).sp
                    val toolLang = remember(name, title, displayText) {
                        SyntaxHighlighter.inferToolLang(name, title, displayText)
                    }
                    val highlighted = remember(displayText, toolLang, colors.isDark) {
                        ChatRenderCache.highlightedCode(displayText, toolLang, colors)
                    }
                    Text(
                        text = highlighted,
                        fontSize = outSp,
                        lineHeight = (outSp.value + 5).sp,
                        fontFamily = FontFamily.Monospace,
                        softWrap = visual.wrapCodeLines,
                        modifier = (if (visual.wrapCodeLines) {
                            Modifier.fillMaxWidth()
                        } else {
                            Modifier.horizontalScroll(rememberScrollState())
                        }).padding(10.dp),
                    )
                }
                if (truncated) {
                    TruncatedOutputFooter(
                        totalChars = body.length,
                        onExpand = { showFull = true },
                    )
                }
            }
        }
    }
}

@Composable
private fun TruncatedOutputFooter(
    totalChars: Int,
    onExpand: () -> Unit,
) {
    val colors = PledTheme.colors
    HorizontalDivider(thickness = 1.dp, color = colors.line)
    Row(
        modifier = Modifier
            .fillMaxWidth()
            .clickable(onClick = onExpand)
            .padding(horizontal = 10.dp, vertical = 6.dp),
        verticalAlignment = Alignment.CenterVertically,
        horizontalArrangement = Arrangement.SpaceBetween,
    ) {
        Text(
            text = "Preview capped · ${formatKb(totalChars)}",
            fontSize = 11.sp,
            fontFamily = FontFamily.Monospace,
            color = colors.fgFaint,
        )
        Text(
            text = "Show full output",
            fontSize = 11.sp,
            fontWeight = FontWeight.Medium,
            color = colors.accentText,
        )
    }
}

@Composable
private fun MarkdownContent(
    markdown: String,
    onCopyCode: (String) -> Unit,
) {
    val colors = PledTheme.colors
    val visual = PledTheme.visual
    val blocks = remember(markdown, colors.isDark, visual.codeFontScale) {
        ChatRenderCache.renderedMarkdown(markdown, colors, visual.codeFontScale)
    }
    Column(verticalArrangement = Arrangement.spacedBy(6.dp)) {
        blocks.forEach { block ->
            when (block) {
                is RenderedMarkdownBlock.Heading -> {
                    val (size, weight) = when (block.level) {
                        1 -> 17.sp to FontWeight.SemiBold
                        2 -> 15.sp to FontWeight.SemiBold
                        else -> 14.sp to FontWeight.Medium
                    }
                    Text(
                        text = block.text,
                        fontSize = size,
                        fontWeight = weight,
                        lineHeight = (size.value + 6).sp,
                        color = colors.fgStrong,
                    )
                }
                is RenderedMarkdownBlock.Paragraph -> Text(
                    text = block.text,
                    fontSize = 14.sp,
                    lineHeight = 21.sp,
                    color = colors.fg,
                )
                is RenderedMarkdownBlock.BulletItem -> Row(horizontalArrangement = Arrangement.spacedBy(8.dp)) {
                    Text("•", color = colors.fgDim, fontSize = 14.sp, lineHeight = 21.sp)
                    Text(
                        text = block.text,
                        fontSize = 14.sp,
                        lineHeight = 21.sp,
                        color = colors.fg,
                        modifier = Modifier.weight(1f),
                    )
                }
                is RenderedMarkdownBlock.NumberedItem -> Row(horizontalArrangement = Arrangement.spacedBy(8.dp)) {
                    Text(block.number, color = colors.fgDim, fontSize = 14.sp, lineHeight = 21.sp)
                    Text(
                        text = block.text,
                        fontSize = 14.sp,
                        lineHeight = 21.sp,
                        color = colors.fg,
                        modifier = Modifier.weight(1f),
                    )
                }
                is RenderedMarkdownBlock.Quote -> {
                    val barColor = colors.lineStrong
                    Text(
                        text = block.text,
                        fontSize = 13.5.sp,
                        lineHeight = 20.sp,
                        fontStyle = FontStyle.Italic,
                        color = colors.fgDim,
                        modifier = Modifier
                            .fillMaxWidth()
                            .padding(vertical = 2.dp)
                            .drawBehind {
                                drawRect(
                                    color = barColor,
                                    topLeft = Offset.Zero,
                                    size = Size(2.dp.toPx(), size.height),
                                )
                            }
                            .padding(start = 12.dp),
                    )
                }
                is RenderedMarkdownBlock.Divider -> HorizontalDivider(thickness = 1.dp, color = colors.line)
                is RenderedMarkdownBlock.CodeBlock -> CodeBlockCard(
                    language = block.language,
                    code = block.code,
                    isDiff = block.isDiff,
                    onCopy = { onCopyCode(block.code) },
                )
            }
        }
    }
}

@Composable
private fun CodeBlockCard(
    language: String?,
    code: String,
    isDiff: Boolean,
    onCopy: () -> Unit,
) {
    val colors = PledTheme.colors
    val visual = PledTheme.visual
    val codeSp = (12f * visual.codeFontScale).sp
    var showFull by remember(code) { mutableStateOf(false) }
    val (displayCode, truncated) = remember(code, showFull) {
        if (showFull) code to false else truncatePreview(code)
    }
    Column(
        modifier = Modifier
            .fillMaxWidth()
            .clip(PledRadii.ShapeMd)
            .background(colors.bgSide)
            .border(1.dp, colors.line, PledRadii.ShapeMd),
    ) {
        Row(
            modifier = Modifier
                .fillMaxWidth()
                .height(30.dp)
                .background(colors.surface)
                .padding(horizontal = 10.dp),
            verticalAlignment = Alignment.CenterVertically,
            horizontalArrangement = Arrangement.SpaceBetween,
        ) {
            Text(
                text = language ?: "code",
                fontSize = 11.sp,
                fontFamily = FontFamily.Monospace,
                color = colors.fgDim,
            )
            InlineMetaAction(icon = PledIcons.Copy, label = "Copy", onClick = onCopy)
        }
        HorizontalDivider(thickness = 1.dp, color = colors.line)
        if (isDiff) {
            DiffBlock(text = displayCode, modifier = Modifier.padding(vertical = 4.dp))
        } else {
            val highlighted = remember(displayCode, language, colors.isDark) {
                ChatRenderCache.highlightedCode(displayCode, language, colors)
            }
            Text(
                text = highlighted,
                fontSize = codeSp,
                lineHeight = (codeSp.value + 6).sp,
                fontFamily = FontFamily.Monospace,
                softWrap = visual.wrapCodeLines,
                modifier = (if (visual.wrapCodeLines) {
                    Modifier.fillMaxWidth()
                } else {
                    Modifier.horizontalScroll(rememberScrollState())
                }).padding(10.dp),
            )
        }
        if (truncated) {
            TruncatedOutputFooter(
                totalChars = code.length,
                onExpand = { showFull = true },
            )
        }
    }
}

@Composable
private fun DiffBlock(
    text: String,
    modifier: Modifier = Modifier,
) {
    val colors = PledTheme.colors
    val diffSp = (11.5f * PledTheme.visual.codeFontScale).sp
    val styled = remember(text, colors.isDark) {
        ChatRenderCache.diffText(text, colors)
    }
    Text(
        text = styled,
        fontSize = diffSp,
        lineHeight = (diffSp.value + 5.5f).sp,
        fontFamily = FontFamily.Monospace,
        softWrap = false,
        modifier = modifier
            .fillMaxWidth()
            .horizontalScroll(rememberScrollState())
            .padding(horizontal = 10.dp, vertical = 2.dp),
    )
}

@Composable
private fun PermissionCard(
    permission: PermissionUiState,
    onReply: (RcPermissionDecision, String?) -> Unit,
) {
    val colors = PledTheme.colors
    var reason by remember(permission.id) { mutableStateOf("") }
    val riskColor = when (permission.risk) {
        "catastrophic" -> colors.red
        "confirm" -> colors.yellow
        "safe" -> colors.green
        else -> colors.fgDim
    }
    val accentBar = if (permission.risk == "catastrophic") colors.red else colors.yellow
    Column(
        modifier = Modifier
            .fillMaxWidth()
            .clip(PledRadii.ShapeMd)
            .background(colors.surface)
            .border(1.dp, colors.lineStrong, PledRadii.ShapeMd)
            .drawBehind {
                drawRect(
                    color = accentBar,
                    topLeft = Offset.Zero,
                    size = Size(2.dp.toPx(), size.height),
                )
            }
            .padding(start = 14.dp, end = 12.dp, top = 12.dp, bottom = 12.dp),
        verticalArrangement = Arrangement.spacedBy(8.dp),
    ) {
            Row(
                verticalAlignment = Alignment.CenterVertically,
                horizontalArrangement = Arrangement.spacedBy(8.dp),
            ) {
                Text(
                    text = permission.title,
                    fontSize = 13.5.sp,
                    fontWeight = FontWeight.Medium,
                    color = colors.fgStrong,
                    modifier = Modifier.weight(1f),
                )
                permission.risk?.let { risk ->
                    PledChip(
                        text = risk,
                        fg = riskColor,
                        bg = riskColor.copy(alpha = 0.12f),
                        border = riskColor.copy(alpha = 0.30f),
                        monospace = true,
                    )
                }
            }
            Text(
                text = "${permission.agentName} · ${permission.tool}",
                fontSize = 11.sp,
                fontFamily = FontFamily.Monospace,
                color = colors.fgFaint,
            )
            if (permission.detail.isNotBlank()) {
                Box(
                    modifier = Modifier
                        .fillMaxWidth()
                        .clip(RoundedCornerShape(PledRadii.Sm))
                        .background(colors.bgSide)
                        .border(1.dp, colors.line, RoundedCornerShape(PledRadii.Sm))
                        .padding(9.dp),
                ) {
                    Text(
                        text = permission.detail,
                        fontSize = 11.5.sp,
                        lineHeight = 16.sp,
                        fontFamily = FontFamily.Monospace,
                        color = colors.fg,
                    )
                }
            }
            PledTextField(
                value = reason,
                onValueChange = { reason = it },
                placeholder = "Optional reason…",
                minHeight = 32.dp,
            )
            Row(
                modifier = Modifier.fillMaxWidth(),
                horizontalArrangement = Arrangement.spacedBy(6.dp),
            ) {
                PledPrimaryButton(
                    text = "Once",
                    compact = true,
                    height = 30.dp,
                    onClick = { onReply(RcPermissionDecision.ALLOW_ONCE, reason) },
                    modifier = Modifier.weight(1f),
                )
                PledSecondaryButton(
                    text = "Session",
                    compact = true,
                    height = 30.dp,
                    onClick = { onReply(RcPermissionDecision.ALLOW_SESSION, reason) },
                    modifier = Modifier.weight(1f),
                )
                PledSecondaryButton(
                    text = "Project",
                    compact = true,
                    height = 30.dp,
                    onClick = { onReply(RcPermissionDecision.ALLOW_PROJECT, reason) },
                    modifier = Modifier.weight(1f),
                )
                PledSecondaryButton(
                    text = "Deny",
                    compact = true,
                    height = 30.dp,
                    tint = colors.red,
                    bgColor = colors.redSoft,
                    borderColor = colors.red.copy(alpha = 0.40f),
                    onClick = { onReply(RcPermissionDecision.DENY, reason) },
                    modifier = Modifier.weight(1f),
                )
            }
        }
}

@Composable
private fun QuestionCard(
    question: QuestionUiState,
    onReply: (List<Int>, String?, Boolean) -> Unit,
) {
    val colors = PledTheme.colors
    val selected = remember(question.id) { mutableStateListOf<Int>() }
    var freeText by remember(question.id) { mutableStateOf("") }
    val accentBar = colors.fgDim

    Column(
        modifier = Modifier
            .fillMaxWidth()
            .clip(PledRadii.ShapeMd)
            .background(colors.surface)
            .border(1.dp, colors.lineStrong, PledRadii.ShapeMd)
            .drawBehind {
                drawRect(
                    color = accentBar,
                    topLeft = Offset.Zero,
                    size = Size(2.dp.toPx(), size.height),
                )
            }
            .padding(start = 14.dp, end = 12.dp, top = 12.dp, bottom = 12.dp),
        verticalArrangement = Arrangement.spacedBy(8.dp),
    ) {
            Text(
                text = question.header.ifBlank { "Question" },
                fontSize = 11.sp,
                fontFamily = FontFamily.Monospace,
                color = colors.fgDim,
            )
            Text(
                text = question.question,
                fontSize = 14.sp,
                fontWeight = FontWeight.Medium,
                color = colors.fgStrong,
            )
            question.options.forEachIndexed { idx, opt ->
                val isSelected = idx in selected
                Surface(
                    modifier = Modifier
                        .fillMaxWidth()
                        .clickable {
                            if (question.multiSelect) {
                                if (isSelected) selected.remove(idx) else selected.add(idx)
                            } else {
                                selected.clear()
                                selected.add(idx)
                            }
                        },
                    color = if (isSelected) colors.sel else colors.surface2,
                    shape = RoundedCornerShape(PledRadii.Sm),
                    border = BorderStroke(1.dp, if (isSelected) colors.lineStrong else colors.line),
                ) {
                    Row(
                        modifier = Modifier.padding(horizontal = 6.dp, vertical = 4.dp),
                        verticalAlignment = Alignment.CenterVertically,
                    ) {
                        if (question.multiSelect) {
                            Checkbox(
                                checked = isSelected,
                                onCheckedChange = { checked ->
                                    if (checked && idx !in selected) selected.add(idx)
                                    if (!checked) selected.remove(idx)
                                },
                                colors = CheckboxDefaults.colors(
                                    checkedColor = colors.accent,
                                    checkmarkColor = colors.onAccent,
                                    uncheckedColor = colors.lineStrong,
                                ),
                            )
                        } else {
                            RadioButton(
                                selected = isSelected,
                                onClick = {
                                    selected.clear()
                                    selected.add(idx)
                                },
                                colors = RadioButtonDefaults.colors(
                                    selectedColor = colors.accent,
                                    unselectedColor = colors.lineStrong,
                                ),
                            )
                        }
                        Column(modifier = Modifier.weight(1f)) {
                            Text(
                                text = if (opt.recommended) "${opt.label} (Recommended)" else opt.label,
                                fontSize = 13.sp,
                                color = colors.fgStrong,
                            )
                            if (opt.description.isNotBlank()) {
                                Text(
                                    text = opt.description,
                                    fontSize = 11.5.sp,
                                    color = colors.fgDim,
                                )
                            }
                        }
                    }
                }
            }
            PledTextField(
                value = freeText,
                onValueChange = { freeText = it },
                placeholder = "Or type a custom answer…",
                singleLine = false,
                maxLines = 3,
            )
            Row(
                modifier = Modifier.fillMaxWidth(),
                horizontalArrangement = Arrangement.End,
            ) {
                TextButton(onClick = { onReply(emptyList(), null, true) }) {
                    Text("Cancel", color = colors.fgDim)
                }
                Spacer(Modifier.width(8.dp))
                PledPrimaryButton(
                    text = "Submit",
                    compact = true,
                    height = 32.dp,
                    enabled = selected.isNotEmpty() || freeText.isNotBlank(),
                    onClick = { onReply(selected.toList(), freeText, false) },
                )
            }
        }
}

private fun formatDuration(ms: Long): String = when {
    ms < 1000L -> "${ms}ms"
    ms < 60_000L -> String.format(java.util.Locale.US, "%.1fs", ms / 1000.0)
    else -> "${ms / 60_000L}m${(ms % 60_000L) / 1000L}s"
}

private fun copyToClipboard(context: Context, text: String) {
    val manager = context.getSystemService(Context.CLIPBOARD_SERVICE) as? ClipboardManager ?: return
    manager.setPrimaryClip(ClipData.newPlainText("Pled RC", text))
}
