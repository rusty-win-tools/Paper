using System.Text.Json;
using Microsoft.UI;
using Microsoft.UI.Xaml;
using Microsoft.UI.Xaml.Automation;
using Microsoft.UI.Xaml.Controls;
using Microsoft.UI.Xaml.Input;
using Microsoft.UI.Xaml.Media;
using Microsoft.UI.Xaml.Media.Imaging;
using Microsoft.UI.Xaml.Shapes;
using Windows.ApplicationModel.DataTransfer;
using Windows.Foundation;
using Windows.Storage.Streams;
using Windows.System;
using Path = System.IO.Path;

namespace RustyPreview;

public sealed partial class MainWindow
{
    private enum Desk { Edit, Fields, Sign, Read, Pages, Export }

    private readonly Grid paperDesk = new();
    private readonly ProgressBar paperBusy = new() { IsIndeterminate = true, Width = 84, VerticalAlignment = VerticalAlignment.Center };
    private readonly TextBlock progressLabel = Caption("");
    private readonly ScrollViewer inspector = new() { Padding = new Thickness(14, 12, 18, 12), HorizontalContentAlignment = HorizontalAlignment.Stretch };
    private readonly Grid workspace = new();
    private readonly ScrollViewer start = new() { HorizontalContentAlignment = HorizontalAlignment.Center, VerticalContentAlignment = VerticalAlignment.Center };
    private readonly Panel fileActions = RustyUi.Toolbar();
    private Button saveCopy = new();
    private Grid progressStrip = new();
    private Button cancelTask = new();
    private readonly ContentControl paperToolbar = new() { HorizontalContentAlignment = HorizontalAlignment.Stretch };
    private readonly StackPanel tools = new() { Spacing = 10 };
    private readonly Image sheet = new() { Stretch = Stretch.Fill };
    private readonly Canvas overlay = new() { Background = new SolidColorBrush(Colors.Transparent) };
    private readonly Grid surface = new() { HorizontalAlignment = HorizontalAlignment.Center, VerticalAlignment = VerticalAlignment.Center };
    private readonly ScrollViewer viewport = new()
    {
        HorizontalScrollMode = ScrollMode.Enabled, HorizontalScrollBarVisibility = ScrollBarVisibility.Auto,
        VerticalScrollBarVisibility = ScrollBarVisibility.Auto, Padding = new Thickness(8),
        HorizontalContentAlignment = HorizontalAlignment.Center, VerticalContentAlignment = VerticalAlignment.Center
    };
    private readonly TextBox wording = new() { Header = "Text to place", AcceptsReturn = true, MaxHeight = 130, MaxLength = 4000, TextWrapping = TextWrapping.Wrap };
    private readonly NumberBox fontPoints = new() { Header = "Size (pt)", Minimum = 5, Maximum = 120, Value = 14, MinWidth = 0 };
    private readonly NumberBox penPoints = new() { Header = "Stroke (pt)", Minimum = .4, Maximum = 12, Value = 2, MinWidth = 0 };
    private readonly CheckBox strong = new() { Content = "Bold", VerticalAlignment = VerticalAlignment.Bottom };
    private readonly ComboBox ink = new() { Header = "Ink", ItemsSource = new[] { "Black", "Blue", "Red", "Green" }, SelectedIndex = 0, HorizontalAlignment = HorizontalAlignment.Stretch };
    private Grid markStyle = new();
    private readonly TextBox recognized = new() { Header = "Page text", AcceptsReturn = true, IsReadOnly = true, TextWrapping = TextWrapping.Wrap, MinHeight = 112, MaxHeight = 260 };
    private readonly TextBox searchText = new() { Header = "Find on recognized pages", PlaceholderText = "Type a phrase and press Enter", MaxLength = 256 };
    private readonly TextBox copyName = new() { Header = "New file name (without .pdf)", MaxLength = 180 };
    private readonly ComboBox recognitionLanguage = new() { Header = "OCR language", HorizontalAlignment = HorizontalAlignment.Stretch };
    private Grid? activeDesk;
    private Desk activeMode;
    private JsonElement info;
    private bool processing, dirty;
    private string tool = "select";
    private double magnification = 1;
    private int selectedField;
    private Point? origin;
    private uint contact;
    private readonly List<double[]> stroke = [];
    private TextBlock? zoomValue;
    private sealed record InspectorEdit(Func<bool> Changed, Func<object> Request, int Mark = -1);
    private InspectorEdit? editor;
    private double[]? textArea;
    private bool HasDraft => editor?.Changed() == true;

    private bool HasPdf => info.ValueKind == JsonValueKind.Object;
    private int PageIndex => info.GetProperty("index").GetInt32();
    private JsonElement Pages => info.GetProperty("pages");
    private int PageCount => Pages.GetArrayLength();
    private double PageWidth => info.GetProperty("width").GetDouble();
    private double PageHeight => info.GetProperty("height").GetDouble();
    private string FileName => Path.GetFileName(info.GetProperty("path").GetString()) ?? "Document.pdf";

    private static StackPanel Line(params UIElement[] items)
    {
        var panel = new StackPanel { Orientation = Orientation.Horizontal, Spacing = 8 };
        foreach (var item in items) panel.Children.Add(item);
        return panel;
    }

    private static TextBlock Note(string text)
    {
        var note = Caption(text);
        note.TextWrapping = TextWrapping.Wrap;
        note.TextTrimming = TextTrimming.None;
        return note;
    }

    private void SetupWorkspace()
    {
        var preview = RustyUi.Inset(viewport);
        preview.Padding = new Thickness(0);
        inspector.Content = tools;
        var panel = Card(inspector);
        panel.Padding = new Thickness(0);
        workspace.ColumnDefinitions.Add(new());
        workspace.ColumnDefinitions.Add(new());
        workspace.RowDefinitions.Add(new());
        workspace.RowDefinitions.Add(new());
        workspace.Children.Add(preview);
        workspace.Children.Add(panel);

        // Both panes need a finite viewport, including when the tools sit below the sheet.
        void Fit(double width)
        {
            bool stacked = width < 662;
            workspace.ColumnSpacing = stacked ? 0 : 12;
            workspace.RowSpacing = stacked ? 12 : 0;
            workspace.ColumnDefinitions[1].Width = new GridLength(stacked ? 0 : Math.Clamp(width * .35, 306, 390));
            workspace.RowDefinitions[1].Height = stacked ? new GridLength(.8, GridUnitType.Star) : new GridLength(0);
            Grid.SetRow(panel, stacked ? 1 : 0);
            Grid.SetColumn(panel, stacked ? 0 : 1);
        }
        Fit(900);
        workspace.SizeChanged += (_, args) => Fit(args.NewSize.Width);
        Grid.SetRow(workspace, 2);
        Grid.SetRow(start, 2);
        paperDesk.Children.Add(workspace);
        paperDesk.Children.Add(start);
        markStyle = RustyUi.Cells((new StackPanel { Children = { fontPoints, penPoints } }, 1), (ink, 1.15));
    }

    private void ShowStart()
    {
        string instruction = activeMode switch
        {
            Desk.Fields => "Choose a form to fill in its fields or search for one by name.",
            Desk.Sign => "Open a PDF to sign a page or cover sensitive information in a flat copy.",
            Desk.Read => "Open a PDF to recognize text on this PC, search it or save it as a text file.",
            Desk.Pages => "Open a PDF to rearrange, rotate or number its pages.",
            Desk.Export => "Open a PDF to save a separate copy. Your original stays unchanged.",
            _ => "Open a PDF to enter text, check boxes or draw directly on a page."
        };
        var choose = ActionButton("Open PDF…", OpenPdfAsync, true);
        choose.HorizontalAlignment = HorizontalAlignment.Center;
        ToolTipService.SetToolTip(choose, "Open a PDF (Ctrl+O)");
        var hint = Note("One unencrypted PDF at a time · Up to 128 MiB and 500 pages. Edits stay in memory until you save a copy.");
        hint.TextAlignment = TextAlignment.Center;
        start.Content = new StackPanel
        {
            MaxWidth = 450, Spacing = 14, Padding = new Thickness(12),
            Children = { RustyUi.Empty("\uEA90", "Drop a local PDF here", instruction), choose, hint }
        };
    }

    private void BuildPages()
    {
        CanClosePreviewAsync = async () => !processing && await CanReplaceAsync();
        ReceivePathsAsync = paths =>
        {
            if (processing) throw new InvalidOperationException("Wait for this task to finish or cancel it before opening a PDF.");
            return RunPaperAsync(() => LoadPdfAsync(paths), commit: false);
        };
        Root.AllowDrop = true;
        Root.DragOver += (_, args) =>
        {
            if (!args.DataView.Contains(StandardDataFormats.StorageItems)) return;
            args.AcceptedOperation = processing ? DataPackageOperation.None : DataPackageOperation.Copy;
            args.Handled = true;
        };
        Root.Drop += async (_, args) =>
        {
            if (processing || !args.DataView.Contains(StandardDataFormats.StorageItems)) return;
            args.Handled = true;
            var deferral = args.GetDeferral();
            try
            {
                await GuardAsync(async () =>
                {
                    var items = await args.DataView.GetStorageItemsAsync();
                    await ReceivePathsAsync(items.Select(p => p.Path).ToArray());
                });
            }
            finally { deferral.Complete(); }
        };
        cancelTask = ActionButton("Cancel", async () =>
        {
            await CallAsync(new { op = "cancel" });
            progressLabel.Text = "Stopping at the next processing boundary…";
            cancelTask.Visibility = Visibility.Collapsed;
        });
        cancelTask.Visibility = Visibility.Collapsed;
        progressLabel.TextWrapping = TextWrapping.Wrap;
        AutomationProperties.SetName(paperBusy, "Processing PDF");
        progressStrip = Row(paperBusy, progressLabel, cancelTask);
        progressStrip.Visibility = Visibility.Collapsed;
        paperDesk.RowDefinitions.Add(new() { Height = GridLength.Auto });
        paperDesk.RowDefinitions.Add(new() { Height = GridLength.Auto });
        paperDesk.RowDefinitions.Add(new());
        paperToolbar.Margin = new Thickness(0, 0, 0, 10);
        Grid.SetRow(progressStrip, 1);
        progressStrip.Margin = new Thickness(0, 0, 0, 8);
        surface.Children.Add(sheet);
        surface.Children.Add(overlay);
        viewport.Content = surface;
        viewport.SizeChanged += (_, _) => FitSheet();
        overlay.PointerPressed += StartMark;
        overlay.PointerMoved += DragMark;
        overlay.PointerReleased += EndMark;
        overlay.PointerCaptureLost += (_, _) => CancelMark();
        overlay.PointerWheelChanged += ZoomWheel;
        overlay.RightTapped += async (_, args) =>
        {
            if (processing || !HasPdf || activeMode is not (Desk.Edit or Desk.Sign)) return;
            args.Handled = true;
            await GuardAsync(LeaveToolAsync);
        };
        Root.KeyDown += PaperKeyDown;
        SetupReader();
        SetupPad();
        AutomationProperties.SetName(sheet, "PDF page with current edits");
        AutomationProperties.SetName(overlay, "Drag to draw on the page");
        paperDesk.Children.Add(paperToolbar);
        paperDesk.Children.Add(progressStrip);
        SetupWorkspace();
        saveCopy = ActionButton("Save a copy", () => { GoTo((int)Desk.Export); return Task.CompletedTask; }, true);
        fileActions.Children.Add(ActionButton("Open PDF…", OpenPdfAsync));
        fileActions.Children.Add(ActionButton("Close PDF", ClosePdfAsync));
        fileActions.Children.Add(saveCopy);

        void Register(Desk mode, string title, string glyph)
        {
            var slot = new Grid();
            AddPage(title, glyph, slot, async () =>
            {
                if (HasDraft)
                {
                    if (mode == activeMode) return;
                    if (processing) { GoTo((int)activeMode); return; }
                    try { await CommitEditorAsync(); }
                    catch
                    {
                        GoTo((int)activeMode);
                        throw;
                    }
                    if (slot.Visibility != Visibility.Visible) return;
                }
                CancelMark();
                activeDesk?.Children.Clear();
                activeDesk = slot;
                activeMode = mode;
                tool = mode switch { Desk.Edit => "select", Desk.Sign => "signature", _ => "" };
                slot.Children.Add(paperDesk);
                inspector.ChangeView(null, 0, null);
                RefreshDesk();
            }, fileActions);
        }
        Register(Desk.Edit, "Fill & edit", "\uE70F");
        Register(Desk.Fields, "Form fields", "\uE9D5");
        Register(Desk.Sign, "Sign & redact", "\uE929");
        Register(Desk.Read, "Read text", "\uE8A4");
        Register(Desk.Pages, "Pages", "\uE8A5");
        Register(Desk.Export, "Save a copy", "\uE792");
        AddAccelerator(VirtualKey.O, VirtualKeyModifiers.Control, async () => await GuardAsync(OpenPdfAsync));
        AddAccelerator(VirtualKey.S, VirtualKeyModifiers.Control, () => GoTo((int)Desk.Export));
        AddAccelerator(VirtualKey.W, VirtualKeyModifiers.Control, async () => await GuardAsync(ClosePdfAsync));
        AddAccelerator(VirtualKey.F, VirtualKeyModifiers.Control, () =>
        {
            if (processing || !HasPdf) return;
            GoTo((int)Desk.Read);
            DispatcherQueue.TryEnqueue(() => { searchText.Focus(FocusState.Keyboard); searchText.SelectAll(); });
        });
    }

    private Task CommitEditorAsync() => RunPaperAsync(() => Task.CompletedTask);

    private async Task RunPaperAsync(Func<Task> work, bool commit = true)
    {
        if (processing) return;
        processing = true;
        progressStrip.Visibility = Visibility.Visible;
        progressLabel.Text = "Working…";
        paperToolbar.IsEnabled = inspector.IsEnabled = false;
        viewport.IsHitTestVisible = false;
        try
        {
            if (commit && editor is { } draft && draft.Changed())
            {
                var result = await CallAsync(draft.Request());
                editor = null;
                if (textArea != null)
                {
                    textArea = null;
                    wording.Text = "";
                    tool = "select";
                }
                ClearSearch();
                await DisplayAsync(result, draft.Mark);
            }
            await work();
        }
        finally
        {
            progressStrip.Visibility = cancelTask.Visibility = Visibility.Collapsed;
            paperToolbar.IsEnabled = inspector.IsEnabled = true;
            viewport.IsHitTestVisible = true;
            processing = false;
        }
    }

    private async Task<bool> CanReplaceAsync() => !dirty && !HasDraft && string.IsNullOrEmpty(wording.Text)
        && padStrokes.Count == 0 && !unsavedText || await ConfirmAsync(
        "Discard this session?", "Unsaved edits, the signature pad and recognized text are held in memory. Save a copy or export text first to keep them.", "Discard");

    private Task OpenPdfAsync() => RunPaperAsync(async () =>
    {
        if (await OpenFileAsync(".pdf") is string path) await LoadPdfAsync([path]);
    }, commit: false);

    private async Task LoadPdfAsync(string[] paths)
    {
        if (paths.Length != 1) throw new InvalidOperationException("Open one local PDF at a time.");
        if (!await CanReplaceAsync()) return;
        var result = await CallAsync(new { op = "open", paths });
        ClearSheet();
        await DisplayAsync(result);
        copyName.Text = Path.GetFileNameWithoutExtension(FileName) + " - copy";
        recognitionLanguage.ItemsSource = new[] { "Windows default" }
            .Concat(info.GetProperty("languages").EnumerateArray().Select(item => item.GetString())).ToArray();
        recognitionLanguage.SelectedIndex = 0;
    }

    private Task ClosePdfAsync() => RunPaperAsync(async () =>
    {
        if (!HasPdf || !await CanReplaceAsync()) return;
        await CallAsync(new { op = "close" });
        ClearSheet();
        RefreshDesk();
    }, commit: false);

    private void ClearSheet()
    {
        info = default;
        editor = null;
        textArea = null;
        dirty = false;
        sheet.Source = null;
        origin = null;
        overlay.Children.Clear();
        stroke.Clear();
        ClearPad();
        ClearSearch();
        reading = default;
        unsavedText = false;
        selectedMark = -1;
        fieldQuery = "";
        wording.Text = recognized.Text = searchText.Text = copyName.Text = "";
        selectedField = 0;
        magnification = 1;
    }

    private Task ApplyAsync(object request, int mark = -1, bool commit = true, bool select = false) => RunPaperAsync(async () =>
    {
        var result = await CallAsync(request);
        if (select) tool = "select";
        ClearSearch();
        await DisplayAsync(result, mark);
    }, commit);

    private static async Task<BitmapImage> DecodePageAsync(JsonElement png)
    {
        var data = png.GetBytesFromBase64();
        using var stream = new InMemoryRandomAccessStream();
        using (var writer = new DataWriter(stream))
        {
            writer.WriteBytes(data);
            await writer.StoreAsync();
            writer.DetachStream();
        }
        stream.Seek(0);
        var image = new BitmapImage();
        await image.SetSourceAsync(stream);
        return image;
    }

    private async Task DisplayAsync(JsonElement response, int mark = -1)
    {
        var image = await DecodePageAsync(response.GetProperty("image"));
        var next = response.GetProperty("info").Clone();
        if (!HasPdf || PageIndex != next.GetProperty("index").GetInt32())
        {
            selectedField = 0;
            magnification = 1;
        }
        info = next;
        selectedMark = mark >= 0 && mark < Marks.GetArrayLength() ? mark : -1;
        dirty = info.GetProperty("dirty").GetBoolean();
        SetReading(info.GetProperty("reading"));
        sheet.Source = image;
        RefreshDesk();
    }

    private void RefreshDesk()
    {
        editor = null;
        tools.Children.Clear();
        overlay.Children.Clear();
        fileActions.Visibility = paperToolbar.Visibility = workspace.Visibility = ShowIf(HasPdf);
        saveCopy.Visibility = ShowIf(activeMode != Desk.Export);
        start.Visibility = ShowIf(!HasPdf);
        if (!HasPdf)
        {
            paperToolbar.Content = null;
            ShowStart();
            return;
        }
        start.Content = null;
        var number = new NumberBox { Minimum = 1, Maximum = PageCount, Value = PageIndex + 1, Width = 74, MinWidth = 0, SmallChange = 1 };
        AutomationProperties.SetName(number, "Page number, press Enter to go");
        ToolTipService.SetToolTip(number, "Enter a page number and press Enter");
        number.KeyDown += async (_, args) =>
        {
            if (args.Key == VirtualKey.Enter && double.IsFinite(number.Value))
                await GuardAsync(() => GoPageAsync((int)number.Value - 1));
        };
        Button Command(string glyph, string label, Func<Task> action, bool enabled = true)
        {
            var button = IconButton(glyph, label);
            button.IsEnabled = enabled;
            button.Click += async (_, _) => await GuardAsync(action);
            return button;
        }
        var navigate = Line(Command("\uE76B", "Previous page (Page Up)", () => GoPageAsync(PageIndex - 1), PageIndex > 0),
            number, new TextBlock { Text = $"of {PageCount}", VerticalAlignment = VerticalAlignment.Center },
            Command("\uE76C", "Next page (Page Down)", () => GoPageAsync(PageIndex + 1), PageIndex + 1 < PageCount));
        zoomValue = RustyUi.Cell($"{magnification:P0}", numeric: true);
        zoomValue.MinWidth = 48;
        ToolTipService.SetToolTip(zoomValue, "Zoom relative to fit page");
        var history = Line(
            Command("\uE7A7", "Undo edit (Ctrl+Z)", () => ApplyAsync(new { op = "undo" }), info.GetProperty("undo").GetBoolean()),
            Command("\uE7A6", "Redo edit (Ctrl+Y)", () => ApplyAsync(new { op = "redo" }), info.GetProperty("redo").GetBoolean()));
        var zoom = Line(
            Command("\uE71F", "Zoom out", () => ZoomAsync(.8)),
            zoomValue,
            Command("\uE9A6", "Fit page", () => ZoomAsync(0)),
            Command("\uE8A3", "Zoom in", () => ZoomAsync(1.25)));
        var name = new TextBlock { Text = FileName, IsTextSelectionEnabled = true, VerticalAlignment = VerticalAlignment.Center,
            TextTrimming = TextTrimming.CharacterEllipsis };
        ToolTipService.SetToolTip(name, info.GetProperty("path").GetString());
        var document = new Grid { VerticalAlignment = VerticalAlignment.Center };
        document.ColumnDefinitions.Add(new());
        document.ColumnDefinitions.Add(new() { Width = GridLength.Auto });
        document.Children.Add(name);
        if (dirty)
        {
            var unsaved = RustyUi.Badge("Unsaved");
            unsaved.Margin = new Thickness(8, 0, 0, 0);
            Grid.SetColumn(unsaved, 1);
            document.Children.Add(unsaved);
        }
        var commands = RustyUi.Toolbar(navigate, history, zoom);
        commands.HorizontalAlignment = HorizontalAlignment.Right;
        paperToolbar.Content = RustyUi.Pair(document, commands, 720, .42);
        switch (activeMode)
        {
            case Desk.Edit: BuildMarkTools(false); break;
            case Desk.Sign: BuildMarkTools(true); break;
            case Desk.Fields: BuildFields(); break;
            case Desk.Read: BuildReader(); break;
            case Desk.Pages: BuildPageTools(); break;
            case Desk.Export: BuildExport(); break;
        }
        FitSheet();
    }

    private Task GoPageAsync(int index) => RunPaperAsync(async () =>
        await DisplayAsync(await CallAsync(new { op = "go", index })));

    private Task ZoomAsync(double factor)
    {
        magnification = factor == 0 ? 1 : Math.Clamp(magnification * factor, 1, 8);
        FitSheet();
        return Task.CompletedTask;
    }

    private void FitSheet()
    {
        if (!HasPdf || viewport.ActualWidth <= 20 || viewport.ActualHeight <= 20) return;
        var ratio = Math.Min((viewport.ActualWidth - 20) / PageWidth, (viewport.ActualHeight - 20) / PageHeight);
        surface.Width = PageWidth * ratio * magnification;
        surface.Height = PageHeight * ratio * magnification;
        if (zoomValue != null) zoomValue.Text = $"{magnification:P0}";
        DrawFields();
    }

    private void DrawFields()
    {
        overlay.Children.Clear();
        if (!HasPdf || !double.IsFinite(surface.Width)) return;
        if (activeMode == Desk.Read) DrawHits();
        if (textArea is { } rect)
        {
            var pending = new Border
            {
                Width = rect[2] * Px, Height = rect[3] * Py, BorderBrush = new SolidColorBrush(Colors.RoyalBlue),
                BorderThickness = new Thickness(2), IsHitTestVisible = false,
                Background = new SolidColorBrush(Windows.UI.Color.FromArgb(42, 30, 80, 250))
            };
            Canvas.SetLeft(pending, rect[0] * Px);
            Canvas.SetTop(pending, rect[1] * Py);
            overlay.Children.Add(pending);
            return;
        }
        if (tool == "select") DrawSelection();
        if (activeMode != Desk.Fields && !(activeMode == Desk.Edit && tool == "select")) return;
        int number = 0;
        foreach (var field in info.GetProperty("fields").EnumerateArray())
        {
            int index = number++;
            var area = field.GetProperty("area");
            var box = new Border
            {
                Width = area[2].GetDouble() * surface.Width / PageWidth,
                Height = area[3].GetDouble() * surface.Height / PageHeight,
                BorderBrush = new SolidColorBrush(Colors.RoyalBlue), BorderThickness = new Thickness(index == selectedField ? 2 : 1),
                Background = new SolidColorBrush(Windows.UI.Color.FromArgb((byte)(index == selectedField ? 44 : 12), 40, 90, 255))
            };
            Canvas.SetLeft(box, area[0].GetDouble() * surface.Width / PageWidth);
            Canvas.SetTop(box, area[1].GetDouble() * surface.Height / PageHeight);
            ToolTipService.SetToolTip(box, field.GetProperty("name").GetString());
            box.IsHitTestVisible = activeMode == Desk.Fields;
            box.Tapped += async (_, _) => await GuardAsync(() => RunPaperAsync(() => ShowFieldAsync(PageIndex, index)));
            overlay.Children.Add(box);
        }
    }

    private void StartMark(object sender, PointerRoutedEventArgs args)
    {
        var point = args.GetCurrentPoint(overlay);
        if (processing || !HasPdf || origin != null) return;
        if (point.Properties.IsRightButtonPressed || Holding(VirtualKey.Space))
        {
            StartPan(args);
            return;
        }
        if (string.IsNullOrEmpty(tool) || !point.Properties.IsLeftButtonPressed) return;
        if (HasDraft)
        {
            Notify("Apply or discard the current edit before drawing or dragging.");
            return;
        }
        if (tool == "select")
        {
            SelectForDrag(args, point.Position);
            return;
        }
        if (tool == "signature" && padStrokes.Count == 0)
        {
            Notify("Draw a signature on the white pad first.");
            return;
        }
        if (!overlay.CapturePointer(args.Pointer)) return;
        args.Handled = true;
        contact = args.Pointer.PointerId;
        origin = point.Position;
        stroke.Clear();
        stroke.Add([origin.Value.X, origin.Value.Y]);
        if (tool is "pen" or "freehand")
        {
            var color = ink.SelectedIndex switch { 1 => Colors.DarkBlue, 2 => Colors.Firebrick, 3 => Colors.SeaGreen, _ => Colors.Black };
            var width = double.IsFinite(penPoints.Value) ? penPoints.Value : 2;
            overlay.Children.Add(new Polyline { Stroke = new SolidColorBrush(color), StrokeThickness = Math.Max(1, width * surface.Width / PageWidth), Points = new PointCollection { point.Position } });
        }
        else
        {
            overlay.Children.Add(new Rectangle
            {
                Stroke = new SolidColorBrush(Colors.RoyalBlue), StrokeThickness = 1.5,
                Fill = new SolidColorBrush(tool == "redact" ? Colors.Black : Windows.UI.Color.FromArgb(40, 30, 80, 250))
            });
        }
    }

    private Point Clamped(Point point) => new(Math.Clamp(point.X, 0, surface.Width), Math.Clamp(point.Y, 0, surface.Height));

    private void DragMark(object sender, PointerRoutedEventArgs args)
    {
        if (origin is not Point start || contact != args.Pointer.PointerId) return;
        if (panStart != null) { Pan(args); return; }
        if (overlay.Children.Count == 0) return;
        var point = Clamped(args.GetCurrentPoint(overlay).Position);
        if (tool == "select") { DragSelection(start, point); return; }
        if (overlay.Children[0] is Polyline path)
        {
            if (stroke.Count >= 16_384) return;
            stroke.Add([point.X, point.Y]);
            path.Points.Add(point);
        }
        else if (overlay.Children[0] is Rectangle area)
        {
            Canvas.SetLeft(area, Math.Min(start.X, point.X));
            Canvas.SetTop(area, Math.Min(start.Y, point.Y));
            area.Width = Math.Abs(start.X - point.X);
            area.Height = Math.Abs(start.Y - point.Y);
        }
    }

    private async void EndMark(object sender, PointerRoutedEventArgs args)
    {
        if (origin is not Point start || contact != args.Pointer.PointerId) return;
        if (panStart != null) { CancelMark(); return; }
        if (tool == "select")
        {
            var moved = draggedArea;
            CancelMark();
            if (moved != null) await GuardAsync(() => MoveMarkAsync(moved));
            return;
        }
        var end = Clamped(args.GetCurrentPoint(overlay).Position);
        double sx = PageWidth / surface.Width, sy = PageHeight / surface.Height;
        var points = stroke.Select(p => new[] { p[0] * sx, p[1] * sy }).ToArray();
        CancelMark();
        if (tool is "pen" or "freehand")
        {
            await GuardAsync(() => ApplyAsync(new { op = "stroke", points, color = ink.SelectedIndex,
                width = double.IsFinite(penPoints.Value) ? penPoints.Value : 2, signature = tool == "freehand" }));
            return;
        }
        double x = Math.Min(start.X, end.X) * sx, y = Math.Min(start.Y, end.Y) * sy;
        double w = Math.Abs(start.X - end.X) * sx, h = Math.Abs(start.Y - end.Y) * sy;
        if (tool == "signature")
        {
            await GuardAsync(() => ApplyAsync(new { op = "sign", strokes = padStrokes, area = new[] { x,y,w,h },
                width = double.IsFinite(penPoints.Value) ? penPoints.Value : 2, color = ink.SelectedIndex }, Marks.GetArrayLength(), select: true));
            return;
        }
        bool text = tool is "text" or "replace";
        double size = double.IsFinite(fontPoints.Value) ? fontPoints.Value : 14;
        if (w < 1 || h < 1)
        {
            if (tool is "redact" or "highlight")
            {
                Notify("Drag across the entire area to draw a box.");
                return;
            }
            w = Math.Min(text ? 164 : size, PageWidth);
            h = Math.Min(text ? size * 1.6 : size, PageHeight);
            x = Math.Clamp(text ? x : x - w / 2, 0, PageWidth - w);
            y = Math.Clamp(text ? y : y - h / 2, 0, PageHeight - h);
        }
        var area = new[] { x, y, w, h };
        if (text)
        {
            textArea = area;
            RefreshDesk();
            if (wording.Text.Length != 0) await GuardAsync(CommitEditorAsync);
            else wording.Focus(FocusState.Keyboard);
            return;
        }
        await GuardAsync(() => ApplyAsync(new
        {
            op = "place", kind = tool, area, color = ink.SelectedIndex, body = "", size, bold = false
        }, Marks.GetArrayLength(), select: tool is "check" or "cross"));
    }

    private void CancelMark()
    {
        if (origin == null) return;
        origin = null;
        panStart = null;
        draggedArea = null;
        stroke.Clear();
        overlay.Children.Clear();
        overlay.ReleasePointerCaptures();
        DrawFields();
    }
}
