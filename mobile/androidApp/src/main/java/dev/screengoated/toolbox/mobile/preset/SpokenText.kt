package dev.screengoated.toolbox.mobile.preset

import org.commonmark.ext.gfm.strikethrough.StrikethroughExtension
import org.commonmark.ext.gfm.tables.TableCell
import org.commonmark.ext.gfm.tables.TableRow
import org.commonmark.ext.gfm.tables.TablesExtension
import org.commonmark.node.AbstractVisitor
import org.commonmark.node.Code
import org.commonmark.node.CustomNode
import org.commonmark.node.FencedCodeBlock
import org.commonmark.node.HardLineBreak
import org.commonmark.node.Heading
import org.commonmark.node.HtmlInline
import org.commonmark.node.IndentedCodeBlock
import org.commonmark.node.Link
import org.commonmark.node.ListItem
import org.commonmark.node.OrderedList
import org.commonmark.node.Paragraph
import org.commonmark.node.SoftLineBreak
import org.commonmark.node.Text
import org.commonmark.parser.Parser

private val parser = Parser.builder()
    .extensions(listOf(TablesExtension.create(), StrikethroughExtension.create()))
    .build()

/** `¹`, or `¹ site.example` in the list of sources. */
private val FOOTNOTE = Regex("""^[¹²³⁴⁵⁶⁷⁸⁹].*""")
private val SPACES = Regex("""\s+""")

/**
 * The words of a Markdown answer, one block on a line. A voice that gets the answer
 * as it is reads out stars, table bars and whole link addresses.
 * Windows: `src/overlay/result/spoken_text.rs`.
 */
internal fun spokenText(markdown: String): String {
    val protected = protectMarkdownMath(markdown)
    val document = parser.parse(protected.text)
    applyProseMathSymbolsToAst(document, protected.prefix)
    val words = SpokenWords(protected)
    document.accept(words)
    val lines = words.spoken.lineSequence()
        .map { it.trim().replace(SPACES, " ").trimEnd(',') }
        .filter { line -> line.any(Char::isLetterOrDigit) }
        .toList()
    return if (lines.isEmpty()) markdown else lines.joinToString("\n")
}

private class SpokenWords(private val protected: ProtectedMarkdownMath) : AbstractVisitor() {
    val spoken = StringBuilder()
    private var htmlLiteralDepth = 0

    override fun visit(htmlInline: HtmlInline) {
        htmlLiteralDepth = updateHtmlLiteralDepth(htmlInline.literal, htmlLiteralDepth)
    }

    override fun visit(text: Text) {
        protected.expandPlaceholders(
            text.literal,
            onProse = { spoken.append(it) },
            onSpan = { spoken.append(if (htmlLiteralDepth > 0) it.raw else spokenMath(it.tex)) },
        )
    }

    override fun visit(code: Code) {
        spoken.append(protected.restoreRaw(code.literal))
    }

    override fun visit(softLineBreak: SoftLineBreak) {
        spoken.append('\n')
    }

    override fun visit(hardLineBreak: HardLineBreak) {
        spoken.append('\n')
    }

    override fun visit(link: Link) {
        val start = spoken.length
        visitChildren(link)
        if (FOOTNOTE.matches(spoken.substring(start))) spoken.setLength(start)
    }

    override fun visit(paragraph: Paragraph) {
        visitChildren(paragraph)
        spoken.append('\n')
    }

    override fun visit(heading: Heading) {
        visitChildren(heading)
        spoken.append('\n')
    }

    override fun visit(fencedCodeBlock: FencedCodeBlock) {
        spoken.append(protected.restoreRaw(fencedCodeBlock.literal)).append('\n')
    }

    override fun visit(indentedCodeBlock: IndentedCodeBlock) {
        spoken.append(protected.restoreRaw(indentedCodeBlock.literal)).append('\n')
    }

    override fun visit(listItem: ListItem) {
        spoken.append('\n')
        (listItem.parent as? OrderedList)?.let { list ->
            val position = generateSequence(listItem.previous) { it.previous }.count()
            spoken.append((list.markerStartNumber ?: 1) + position).append(". ")
        }
        visitChildren(listItem)
        spoken.append('\n')
    }

    override fun visit(customNode: CustomNode) {
        visitChildren(customNode)
        if (customNode is TableCell) spoken.append(", ")
        if (customNode is TableRow) spoken.append('\n')
    }
}
