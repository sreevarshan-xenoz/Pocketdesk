# The slideshow in PowerPoint, for Pocketdesk's presenter view: impress.py's
# other half, with the same lines in and out, through PowerPoint's own
# automation in the PowerPoint already running. Exit code 4: none to ask.
#
# It is handed to powershell.exe as one argument, so it has no double quotes.
$ErrorActionPreference = 'Stop'
$stdout = [Console]::OpenStandardOutput()

function Answer($said) {
    # UTF-8 with no mark before it, whatever the console's own is.
    $line = [Text.Encoding]::UTF8.GetBytes((ConvertTo-Json $said -Compress) + [char]10)
    $stdout.Write($line, 0, $line.Length)
    $stdout.Flush()
}

function TextOf($shape) {
    if (-not $shape.HasTextFrame -or -not $shape.TextFrame.HasText) { return '' }
    # Paragraphs end in a carriage return, soft breaks are a vertical tab.
    return [string]$shape.TextFrame.TextRange.Text -replace '\r\n?|\v', [string][char]10
}

function Notes($slide) {
    foreach ($shape in $slide.NotesPage.Shapes) {
        # A placeholder (14) for the body (2) is the notes' own box.
        if ($shape.Type -eq 14 -and $shape.PlaceholderFormat.Type -eq 2) { return TextOf $shape }
    }
    return ''
}

function TitleOf($slide) {
    if ($slide.Shapes.HasTitle) { return TextOf $slide.Shapes.Title }
    return ''
}

function Window {
    if ($app.SlideShowWindows.Count -gt 0) { return $app.SlideShowWindows.Item(1) }
    return $null
}

function Act($window, $wish) {
    $view = $window.View
    switch ([string]$wish.do) {
        'next' { $view.Next() }
        'previous' { $view.Previous() }
        'goto' { $view.GotoSlide([int]$wish.slide) }
        # 3 is a black screen, 1 a running show.
        'black' { if ($view.State -eq 3) { $view.State = 1 } else { $view.State = 3 } }
        'end' { $view.Exit() }
    }
}

function State {
    $window = Window
    if ($null -eq $window) { return @{ showing = $false } }
    $slides = $window.Presentation.Slides
    $said = @{
        showing = $true
        title = [string]$window.Presentation.Name
        slides = [int]$slides.Count
        slide = [int]$slides.Count
        black = $window.View.State -eq 3
    }
    # Past the last slide (5, done) there is no slide to read.
    if ($window.View.State -ne 5) {
        $slide = $window.View.Slide
        $said.slide = [int]$slide.SlideIndex
        $said.notes = Notes $slide
        for ($i = $said.slide + 1; $i -le $said.slides; $i++) {
            $following = $slides.Item($i)
            if (-not $following.SlideShowTransition.Hidden) {
                $said.next = TitleOf $following
                break
            }
        }
    }
    return $said
}

try {
    $app = [Runtime.InteropServices.Marshal]::GetActiveObject('PowerPoint.Application')
} catch {
    exit 4
}
Answer @{ ready = $true }
while ($null -ne ($line = [Console]::In.ReadLine())) {
    $wish = ConvertFrom-Json $line
    $window = Window
    if ($null -ne $window -and $wish.do) {
        # A step PowerPoint will not take (before the first slide) changes nothing.
        try { Act $window $wish } catch { }
    }
    Answer (State)
}
