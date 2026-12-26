# The slideshow in LibreOffice Impress, for Pocketdesk's presenter view.
#
# Run by the server with a Python that has LibreOffice's `uno`, and the name of
# a pipe the running LibreOffice listens on (`soffice --accept=pipe,name=...`),
# which only its own user can open. Each line on stdin is a wish,
# {"do": "" | "next" | "previous" | "black" | "end" | "goto", "slide": 1}, and
# is answered by one line on stdout: the slideshow after it, or
# {"showing": false}. A first line, {"ready": true}, says it reached the
# program. It ends with its stdin.
#
# Exit codes: 3, no `uno` here; 4, nothing listens on the pipe.
import json
import sys
import time

try:
    import uno
except ImportError:
    sys.exit(3)

DOCUMENT = "com.sun.star.presentation.PresentationDocument"
# What a notes page shows beside the notes: the slide itself, and its fields.
NOT_NOTES = ("PageShape", "SlideNumberShape", "HeaderShape", "FooterShape", "DateTimeShape")


def desktop(pipe):
    """LibreOffice's desktop, once the pipe is there: it was just asked for."""
    for _ in range(20):
        try:
            return connect(pipe)
        except Exception:
            time.sleep(0.15)
    sys.exit(4)


def connect(pipe):
    local = uno.getComponentContext()
    resolver = local.ServiceManager.createInstanceWithContext(
        "com.sun.star.bridge.UnoUrlResolver", local
    )
    context = resolver.resolve(
        "uno:pipe,name=%s;urp;StarOffice.ComponentContext" % pipe
    )
    return context.ServiceManager.createInstanceWithContext(
        "com.sun.star.frame.Desktop", context
    )


def slideshow(office):
    """The document being shown and its slideshow, or None."""
    documents = office.getComponents().createEnumeration()
    while documents.hasMoreElements():
        document = documents.nextElement()
        if not hasattr(document, "supportsService") or not document.supportsService(DOCUMENT):
            continue
        show = document.getPresentation()
        controller = show.getController() if show.isRunning() else None
        if controller is not None:
            return document, show, controller
    return None


def texts(page):
    for i in range(page.getCount()):
        shape = page.getByIndex(i)
        kind = shape.getShapeType().rsplit(".", 1)[-1]
        if hasattr(shape, "getString") and shape.getString().strip():
            yield kind, shape.getString().strip()


def notes(slide):
    found = [t for t in texts(slide.getNotesPage()) if t[0] not in NOT_NOTES]
    # The notes' own box when there is one, else whatever was written there.
    own = [text for kind, text in found if kind == "NotesShape"]
    return "\n".join(own or [text for _, text in found])


def title(slide):
    found = list(texts(slide))
    for kind, text in found:
        if kind == "TitleTextShape":
            return text
    return found[0][1] if found else ""


def act(show, controller, wish):
    do = wish.get("do")
    if do == "next":
        controller.gotoNextEffect()
    elif do == "previous":
        controller.gotoPreviousEffect()
    elif do == "goto":
        controller.gotoSlideIndex(int(wish.get("slide", 1)) - 1)
    elif do == "black":
        if controller.isPaused():
            controller.resume()
        else:
            controller.blankScreen(0)
    elif do == "end":
        show.end()


def state(office):
    running = slideshow(office)
    if running is None:
        return {"showing": False}
    document, _, controller = running
    count = controller.getSlideCount()
    at = controller.getCurrentSlideIndex()
    said = {
        "showing": True,
        "title": getattr(document, "Title", ""),
        "slide": at + 1,
        "slides": count,
        "black": bool(controller.isPaused()),
    }
    # Past the last slide ("click to exit") there is no slide to read.
    if 0 <= at < count:
        said["notes"] = notes(controller.getSlideByIndex(at))
        following = controller.getNextSlideIndex()
        if 0 <= following < count:
            said["next"] = title(controller.getSlideByIndex(following))
    return said


def answer(said):
    sys.stdout.write(json.dumps(said) + "\n")
    sys.stdout.flush()


def main():
    office = desktop(sys.argv[1])
    answer({"ready": True})
    for line in iter(sys.stdin.buffer.readline, b""):
        wish = json.loads(line.decode("utf-8"))
        running = slideshow(office)
        if running is not None and wish.get("do"):
            act(running[1], running[2], wish)
            # The slideshow says its new slide a moment after it is told.
            time.sleep(0.15)
        answer(state(office))


main()
