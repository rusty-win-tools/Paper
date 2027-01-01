using System.Text.Json;
using Microsoft.UI;
using Microsoft.UI.Input;
using Microsoft.UI.Xaml;
using Microsoft.UI.Xaml.Automation;
using Microsoft.UI.Xaml.Controls;
using Microsoft.UI.Xaml.Input;
using Microsoft.UI.Xaml.Media;
using Windows.Foundation;
using Windows.System;
using Windows.UI.Core;

namespace RustyPreview;

public sealed partial class MainWindow
{
    private JsonElement Marks => info.GetProperty("marks");
    private int selectedMark = -1;
    private Point? panStart;
    private bool resizeHandle;
    private double[]? draggedArea;

    private void AddReviewBox()
    {
        if (info.GetProperty("redactions").GetInt32() == 0) return;
        var pages = Pages.EnumerateArray().Select((p, i) => (i, count: p.GetProperty("redactions").GetInt32()))
            .Where(p => p.count > 0).ToArray();
        var review = new ComboBox { Header = "Review redactions", PlaceholderText = "Jump to a page", HorizontalAlignment = HorizontalAlignment.Stretch,
            ItemsSource = pages.Select(p => $"Page {p.i + 1} · {p.count} boxes").ToArray(),
            SelectedIndex = Array.FindIndex(pages, p => p.i == PageIndex) };
        review.SelectionChanged += async (_, _) =>
        {
            if (review.SelectedIndex >= 0)
                await GuardAsync(() => GoPageAsync(pages[review.SelectedIndex].i));
        };
        tools.Children.Add(review);
        var boxes = Marks.EnumerateArray().Select((mark, index) => (mark, index))
            .Where(m => m.mark.GetProperty("label").GetString() == "Redaction").ToArray();
        if (boxes.Length == 0) return;
        var choose = new ComboBox { PlaceholderText = "Inspect a box on this page", HorizontalAlignment = HorizontalAlignment.Stretch,
            ItemsSource = boxes.Select((m, n) => $"Box {n + 1} · mark {m.index + 1}").ToArray() };
        AutomationProperties.SetName(choose, "Inspect a redaction");
        choose.SelectionChanged += async (_, _) =>
        {
            if (choose.SelectedIndex < 0) return;
            var (mark, index) = boxes[choose.SelectedIndex];
            await GuardAsync(() => RunPaperAsync(() =>
            {
                if (activeMode == Desk.Sign) { tool = "select"; selectedMark = index; RefreshDesk(); }
                FocusArea(Marks[index].GetProperty("area"));
                return Task.CompletedTask;
            }));
        };
        tools.Children.Add(choose);
    }

    private void BuildMarkEditor()
    {
        int count = Marks.GetArrayLength();
        if (count == 0) return;
        var pick = new ComboBox
        {
            Header = $"Marks on page · {count}", PlaceholderText = "Select a mark to edit",
            ItemsSource = Marks.EnumerateArray().Select((m, i) => $"{i + 1} · {m.GetProperty("label")}").ToArray(),
            SelectedIndex = tool == "select" ? selectedMark : -1, HorizontalAlignment = HorizontalAlignment.Stretch
        };
        pick.SelectionChanged += async (_, _) =>
        {
            if (pick.SelectedIndex < 0) return;
            int next = pick.SelectedIndex;
            if (tool == "select" && selectedMark == next) return;
            await GuardAsync(() => RunPaperAsync(() =>
            {
                tool = "select";
                selectedMark = next;
                RefreshDesk();
                FocusArea(Marks[next].GetProperty("area"));
                return Task.CompletedTask;
            }));
            if (pick.IsLoaded && next != selectedMark) pick.SelectedIndex = selectedMark;
        };
        tools.Children.Add(pick);
        if (tool != "select" || selectedMark < 0) return;
        var mark = Marks[selectedMark];
        var area = mark.GetProperty("area");
        var style = mark.GetProperty("style");
        bool hasStyle = style.ValueKind == JsonValueKind.Object;
        bool text = hasStyle && style.TryGetProperty("text", out _);
        var body = new TextBox { Header = "Text", AcceptsReturn = true, Text = text ? style.GetProperty("text").GetString() ?? "" : "",
            TextWrapping = TextWrapping.Wrap, MaxLength = 4000, MaxHeight = 148 };
        var bold = new CheckBox { Content = "Bold", IsChecked = text && style.GetProperty("bold").GetBoolean() };
        var opaque = new CheckBox { Content = "White fill", IsChecked = text && style.GetProperty("opaque").GetBoolean() };
        var size = new NumberBox { Header = text ? "Type size (pt)" : "Stroke (pt)", Minimum = text ? 5 : .4, MinWidth = 0,
            Maximum = text ? 120 : 12, Value = hasStyle ? style.GetProperty(text ? "size" : "width").GetDouble() : 2 };
        var color = new ComboBox { Header = "Ink", ItemsSource = ink.ItemsSource, SelectedIndex = mark.GetProperty("color").GetInt32(),
            HorizontalAlignment = HorizontalAlignment.Stretch };
        if (text) { tools.Children.Add(body); tools.Children.Add(RustyUi.Toolbar(bold, opaque)); }
        if (hasStyle) tools.Children.Add(RustyUi.Cells((size, 1), (color, 1.15)));
        else if (mark.GetProperty("label").GetString() is "Check mark" or "Cross") tools.Children.Add(color);
        NumberBox Coordinate(string label, int part) => new() { Header = label, MinWidth = 0,
            Minimum = 0, Maximum = 14400, Value = area[part].GetDouble() };
        var x = Coordinate("Left (pt)", 0);
        var y = Coordinate("Top (pt)", 1);
        var width = Coordinate("Width (pt)", 2);
        var height = Coordinate("Height (pt)", 3);
        tools.Children.Add(RustyUi.Tiles(new[] { x, y, width, height }, 104, 2));
        int index = selectedMark;
        (string, bool, bool, double, int, double, double, double, double) Values() =>
            (body.Text, bold.IsChecked == true, opaque.IsChecked == true, size.Value, color.SelectedIndex,
                x.Value, y.Value, width.Value, height.Value);
        var original = Values();
        editor = new(() => Values() != original, () =>
        {
            double[] bounds = [x.Value, y.Value, width.Value, height.Value];
            if (!bounds.All(double.IsFinite) || !double.IsFinite(size.Value))
                throw new InvalidOperationException("Fill in the mark size, position and dimensions.");
            return new
            {
                op = "edit_mark", index, area = bounds, body = body.Text.ReplaceLineEndings("\n"),
                size = size.Value, opaque = opaque.IsChecked == true, bold = bold.IsChecked == true,
                color = color.SelectedIndex
            };
        }, index);
        tools.Children.Add(Note("Apply changes before dragging. Moving to another page or tool also applies these values."));
        tools.Children.Add(RustyUi.Toolbar(ActionButton("Apply", CommitEditorAsync, true), ActionButton("Discard edits", () =>
        {
            RefreshDesk();
            return Task.CompletedTask;
        })));
        tools.Children.Add(RustyUi.Toolbar(ActionButton("Duplicate", DuplicateMarkAsync), ActionButton("Remove", DeleteMarkAsync)));
    }

    private Task DuplicateMarkAsync() => ApplyAsync(new { op = "duplicate_mark", index = selectedMark }, Marks.GetArrayLength());
    private Task DeleteMarkAsync() => ApplyAsync(new { op = "remove_mark", index = selectedMark }, commit: false);
    private Task MoveMarkAsync(double[] area) => ApplyAsync(new { op = "resize", index = selectedMark, area }, selectedMark);
    private double[] MarkArea => Marks[selectedMark].GetProperty("area").EnumerateArray().Select(n => n.GetDouble()).ToArray();
    private double Px => surface.Width / PageWidth;
    private double Py => surface.Height / PageHeight;

    private void DrawSelection()
    {
        if (selectedMark < 0) return;
        double[] r = draggedArea ?? MarkArea;
        var brush = new SolidColorBrush(Colors.MediumPurple);
        var outline = new Border { BorderThickness = new(2), BorderBrush = brush, Width = r[2] * Px, Height = r[3] * Py,
            IsHitTestVisible = false };
        Canvas.SetLeft(outline, r[0] * Px);
        Canvas.SetTop(outline, r[1] * Py);
        var handle = new Border { Width = 10, Height = 10, Background = brush, IsHitTestVisible = false };
        Canvas.SetLeft(handle, (r[0] + r[2]) * Px - 5);
        Canvas.SetTop(handle, (r[1] + r[3]) * Py - 5);
        overlay.Children.Add(outline);
        overlay.Children.Add(handle);
    }

    private void SelectForDrag(PointerRoutedEventArgs args, Point point)
    {
        resizeHandle = false;
        if (selectedMark >= 0)
        {
            var r = MarkArea;
            resizeHandle = Math.Abs((r[0] + r[2]) * Px - point.X) < 11 && Math.Abs((r[1] + r[3]) * Py - point.Y) < 11;
        }
        if (!resizeHandle)
        {
            selectedMark = -1;
            for (int i = Marks.GetArrayLength() - 1; i >= 0; i--)
            {
                var r = Marks[i].GetProperty("area");
                if (!new Rect(r[0].GetDouble() * Px, r[1].GetDouble() * Py, r[2].GetDouble() * Px, r[3].GetDouble() * Py).Contains(point)) continue;
                if (Marks[i].GetProperty("label").GetString() == "Redaction") { selectedMark = i; break; }
                if (selectedMark < 0) selectedMark = i;
            }
            if (selectedMark < 0 && activeMode == Desk.Edit)
            {
                var fields = info.GetProperty("fields");
                for (int i = 0; i < fields.GetArrayLength(); i++)
                {
                    var r = fields[i].GetProperty("area");
                    if (!new Rect(r[0].GetDouble() * Px, r[1].GetDouble() * Py, r[2].GetDouble() * Px, r[3].GetDouble() * Py).Contains(point)) continue;
                    args.Handled = true;
                    selectedField = i;
                    GoTo((int)Desk.Fields);
                    fieldControl?.Focus(FocusState.Pointer);
                    return;
                }
            }
            RefreshDesk();
        }
        if (selectedMark < 0) { StartPan(args); return; }
        if (!overlay.CapturePointer(args.Pointer)) return;
        args.Handled = true;
        contact = args.Pointer.PointerId;
        origin = point;
    }

    private double[] Translate(double dx, double dy)
    {
        var r = MarkArea;
        r[0] = Math.Clamp(r[0] + dx, 0, Math.Max(0, PageWidth - r[2]));
        r[1] = Math.Clamp(r[1] + dy, 0, Math.Max(0, PageHeight - r[3]));
        return r;
    }

    private void DragSelection(Point start, Point end)
    {
        if (selectedMark < 0) return;
        if (resizeHandle)
        {
            var r = MarkArea;
            r[2] = Math.Min(PageWidth - r[0], Math.Max(2, end.X / Px - r[0]));
            r[3] = Math.Min(PageHeight - r[1], Math.Max(2, end.Y / Py - r[1]));
            draggedArea = r;
        }
        else draggedArea = Translate((end.X - start.X) / Px, (end.Y - start.Y) / Py);
        overlay.Children.Clear();
        DrawSelection();
    }

    private void FocusArea(JsonElement area)
    {
        magnification = Math.Clamp(PageWidth * .67 / area[2].GetDouble(), 1.3, 4);
        FitSheet();
        CenterOn((area[0].GetDouble() + area[2].GetDouble() / 2) * Px,
            (area[1].GetDouble() + area[3].GetDouble() / 2) * Py);
    }

    private void CenterOn(double x, double y) => DispatcherQueue.TryEnqueue(() =>
        viewport.ChangeView(Math.Max(0, x - viewport.ActualWidth / 2), Math.Max(0, y - viewport.ActualHeight / 2), null, true));

    private void StartPan(PointerRoutedEventArgs args)
    {
        if (!overlay.CapturePointer(args.Pointer)) return;
        args.Handled = true;
        contact = args.Pointer.PointerId;
        origin = args.GetCurrentPoint(viewport).Position;
        panStart = new Point(viewport.HorizontalOffset, viewport.VerticalOffset);
    }

    private void Pan(PointerRoutedEventArgs args)
    {
        if (origin is not Point start || panStart is not Point pan) return;
        var p = args.GetCurrentPoint(viewport).Position;
        viewport.ChangeView(Math.Max(0, pan.X + start.X - p.X), Math.Max(0, pan.Y + start.Y - p.Y), null, true);
    }

    private void ZoomWheel(object sender, PointerRoutedEventArgs args)
    {
        if (!HasPdf || processing || origin != null) return;
        var p = args.GetCurrentPoint(overlay);
        if (p.Properties.IsHorizontalMouseWheel) return;
        args.Handled = true;
        double before = magnification;
        magnification = Math.Clamp(magnification * Math.Pow(1.16, p.Properties.MouseWheelDelta / 120.0), 1, 8);
        FitSheet();
        if (before != magnification) CenterOn(p.Position.X * magnification / before, p.Position.Y * magnification / before);
    }

    private static bool Holding(VirtualKey key) =>
        InputKeyboardSource.GetKeyStateForCurrentThread(key).HasFlag(CoreVirtualKeyStates.Down);

    private async void PaperKeyDown(object sender, KeyRoutedEventArgs args)
    {
        if (processing || !HasPdf) return;
        bool typing = FocusManager.GetFocusedElement(Root.XamlRoot) is TextBox or NumberBox or ComboBox;
        if (typing && textArea == null) return;
        if (args.Key == VirtualKey.Escape && activeMode is Desk.Edit or Desk.Sign)
        {
            args.Handled = true;
            await GuardAsync(LeaveToolAsync);
            return;
        }
        if (typing || origin != null) return;
        bool control = Holding(VirtualKey.Control);
        bool mark = selectedMark >= 0 && tool == "select";
        Func<Task>? run = (control, args.Key) switch
        {
            (true, VirtualKey.Z) when Holding(VirtualKey.Shift) && info.GetProperty("redo").GetBoolean() => () => ApplyAsync(new { op = "redo" }),
            (true, VirtualKey.Z) when info.GetProperty("undo").GetBoolean() => () => ApplyAsync(new { op = "undo" }),
            (true, VirtualKey.Y) when info.GetProperty("redo").GetBoolean() => () => ApplyAsync(new { op = "redo" }),
            (false, VirtualKey.PageUp) when PageIndex > 0 => () => GoPageAsync(PageIndex - 1),
            (false, VirtualKey.PageDown) when PageIndex + 1 < PageCount => () => GoPageAsync(PageIndex + 1),
            (true, VirtualKey.Left) when activeMode == Desk.Pages && PageIndex > 0 => () => ApplyAsync(new { op = "move", target = PageIndex - 1 }),
            (true, VirtualKey.Right) when activeMode == Desk.Pages && PageIndex + 1 < PageCount => () => ApplyAsync(new { op = "move", target = PageIndex + 1 }),
            (true, VirtualKey.D) when mark => DuplicateMarkAsync,
            (false, VirtualKey.Delete) when mark => DeleteMarkAsync,
            (false, VirtualKey.Left) when mark && !HasDraft => () => MoveMarkAsync(Translate(-1, 0)),
            (false, VirtualKey.Right) when mark && !HasDraft => () => MoveMarkAsync(Translate(1, 0)),
            (false, VirtualKey.Up) when mark && !HasDraft => () => MoveMarkAsync(Translate(0, -1)),
            (false, VirtualKey.Down) when mark && !HasDraft => () => MoveMarkAsync(Translate(0, 1)),
            _ => null
        };
        if (run == null) return;
        args.Handled = true;
        await GuardAsync(run);
    }
}
