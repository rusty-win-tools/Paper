using Microsoft.UI;
using Microsoft.UI.Xaml;
using Microsoft.UI.Xaml.Automation;
using Microsoft.UI.Xaml.Controls;
using Microsoft.UI.Xaml.Input;
using Microsoft.UI.Xaml.Media;
using Microsoft.UI.Xaml.Shapes;
using Windows.Foundation;

namespace RustyPreview;

public sealed partial class MainWindow
{
    private readonly Canvas pad = new() { Background = new SolidColorBrush(Colors.White), Width = 300, Height = 135 };
    private readonly List<List<double[]>> padStrokes = [];
    private readonly Viewbox signatureBox = new() { MaxHeight = 135, Stretch = Stretch.Uniform };
    private uint? padPointer;
    private Polyline? currentStroke;

    private void SetupPad()
    {
        AutomationProperties.SetName(pad, "Signature pad. Draw with a pen or mouse.");
        signatureBox.Child = pad;
        pad.PointerPressed += (_, args) =>
        {
            if (processing || padPointer != null || !args.GetCurrentPoint(pad).Properties.IsLeftButtonPressed) return;
            if (padStrokes.Count >= 100)
            {
                Notify("The pad holds 100 strokes. Clear the pad or undo a stroke.");
                return;
            }
            if (!pad.CapturePointer(args.Pointer)) return;
            args.Handled = true;
            padPointer = args.Pointer.PointerId;
            padStrokes.Add([]);
            currentStroke = PadLine();
            pad.Children.Add(currentStroke);
            AppendPadPoint(args);
        };
        pad.PointerMoved += (_, args) => AppendPadPoint(args);
        pad.PointerReleased += (_, args) =>
        {
            if (padPointer != args.Pointer.PointerId) return;
            AppendPadPoint(args);
            FinishPadStroke();
            pad.ReleasePointerCapture(args.Pointer);
        };
        pad.PointerCaptureLost += (_, _) => FinishPadStroke();
        ink.SelectionChanged += (_, _) => PaintPad();
        penPoints.ValueChanged += (_, _) => PaintPad();
    }

    private void AppendPadPoint(PointerRoutedEventArgs args)
    {
        if (padPointer != args.Pointer.PointerId || currentStroke == null) return;
        var points = padStrokes[^1];
        if (points.Count >= 4000) return;
        var at = args.GetCurrentPoint(pad).Position;
        double x = Math.Clamp(at.X, 0, pad.Width), y = Math.Clamp(at.Y, 0, pad.Height);
        if (points.Count != 0 && Math.Abs(points[^1][0] - x) + Math.Abs(points[^1][1] - y) < .4) return;
        points.Add([x, y]);
        currentStroke.Points.Add(new Point(x, y));
    }

    private void FinishPadStroke()
    {
        if (padPointer == null) return;
        padPointer = null;
        currentStroke = null;
        if (padStrokes[^1].Count < 2) padStrokes.RemoveAt(padStrokes.Count - 1);
        PaintPad();
    }

    private void ClearPad()
    {
        padPointer = null;
        currentStroke = null;
        pad.ReleasePointerCaptures();
        padStrokes.Clear();
        pad.Children.Clear();
    }

    private Polyline PadLine() => new()
    {
        Stroke = new SolidColorBrush(ink.SelectedIndex switch
        {
            1 => Colors.DarkBlue, 2 => Colors.Firebrick, 3 => Colors.SeaGreen, _ => Colors.Black
        }),
        StrokeThickness = double.IsFinite(penPoints.Value) ? penPoints.Value : 2,
        Points = new PointCollection(), StrokeLineJoin = PenLineJoin.Round, IsHitTestVisible = false
    };

    private void PaintPad()
    {
        if (padPointer != null) return;
        pad.Children.Clear();
        pad.Children.Add(new Line { X1 = 9, Y1 = 108, X2 = 291, Y2 = 108, Stroke = new SolidColorBrush(Colors.LightGray), StrokeThickness = 1 });
        foreach (var stroke in padStrokes)
        {
            var line = PadLine();
            foreach (var point in stroke) line.Points.Add(new Point(point[0], point[1]));
            pad.Children.Add(line);
        }
    }

    private void ShowPad()
    {
        PaintPad();
        tools.Children.Add(Heading("Signature pad"));
        tools.Children.Add(signatureBox);
        tools.Children.Add(RustyUi.Toolbar(ActionButton("Undo stroke", () =>
        {
            if (padStrokes.Count > 0 && padPointer == null) padStrokes.RemoveAt(padStrokes.Count - 1);
            PaintPad();
            return Task.CompletedTask;
        }), ActionButton("Clear", () =>
        {
            ClearPad();
            PaintPad();
            return Task.CompletedTask;
        })));
        tools.Children.Add(Note("Clearing this pad leaves placed copies unchanged."));
    }
}
