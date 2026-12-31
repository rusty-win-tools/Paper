using System.Text.Json;
using Microsoft.UI.Xaml;
using Microsoft.UI.Xaml.Automation;
using Microsoft.UI.Xaml.Controls;
using Windows.System;

namespace RustyPreview;

public sealed partial class MainWindow
{
    private void BuildMarkTools(bool signing)
    {
        if (textArea is { } area)
        {
            bool replace = tool == "replace";
            tools.Children.Add(Heading(replace ? "Replace text" : "Place text"));
            tools.Children.Add(Note(replace
                ? "The outlined area will be white. Leave text empty for a white patch. This is not redaction."
                : "Enter text for the outlined box. It will shrink to fit."));
            tools.Children.Add(wording);
            tools.Children.Add(fontPoints);
            tools.Children.Add(strong);
            tools.Children.Add(ink);
            editor = new(() => true, () =>
            {
                if (!replace && string.IsNullOrWhiteSpace(wording.Text))
                    throw new InvalidOperationException("Enter text or cancel this box first.");
                return new
                {
                    op = "place", kind = tool, area, body = wording.Text.ReplaceLineEndings("\n"),
                    color = ink.SelectedIndex, size = double.IsFinite(fontPoints.Value) ? fontPoints.Value : 14,
                    bold = strong.IsChecked == true
                };
            }, Marks.GetArrayLength());
            tools.Children.Add(Line(ActionButton("Apply", CommitEditorAsync, true), ActionButton("Cancel box", LeaveToolAsync)));
            return;
        }
        string[] codes = signing ? ["signature", "freehand", "redact", "select"] : ["select", "text", "replace", "check", "cross", "highlight", "pen"];
        string[] names = signing ? ["Place signature", "Sign directly", "Redact", "Select"] : ["Select", "Text", "Replace", "Check", "Cross", "Highlight", "Pen"];
        var select = new ComboBox { Header = "Page tool", ItemsSource = names, SelectedIndex = Array.IndexOf(codes, tool), HorizontalAlignment = HorizontalAlignment.Stretch };
        select.SelectionChanged += async (_, _) =>
        {
            if (select.SelectedIndex < 0 || tool == codes[select.SelectedIndex]) return;
            string next = codes[select.SelectedIndex];
            await GuardAsync(() => RunPaperAsync(() =>
            {
                CancelMark();
                tool = next;
                if (tool != "select") selectedMark = -1;
                RefreshDesk();
                return Task.CompletedTask;
            }));
            if (select.IsLoaded && tool != next) select.SelectedIndex = Array.IndexOf(codes, tool);
        };
        tools.Children.Add(select);
        tools.Children.Add(Note(tool switch
        {
            "select" => "Click a mark to edit it, drag it to move or pull its lower-right handle to resize. Right-drag to pan.",
            "text" => "Click on the page or drag a box, then type. You can also enter text first.",
            "replace" => "Drag over old text to put new text on white. Use Redact for sensitive text.",
            "highlight" => "Drag to highlight. A highlight does not hide information.",
            "pen" => "Draw directly on the page. Each stroke is a separate mark.",
            "freehand" => "Sign directly on the page. Each stroke is a visual mark, not a digital certificate.",
            "signature" => "Draw in the pad, then click the page or drag a box to fit. Reuse until you close this PDF. Visual mark only, not a certificate.",
            "redact" => "Drag across sensitive areas. Leave a generous margin. Only the flat PDF copy removes the underlying content.",
            _ => "Click to place a mark, or drag to size it."
        }));
        if (tool is "text" or "replace")
        {
            tools.Children.Add(wording);
            tools.Children.Add(fontPoints);
            tools.Children.Add(strong);
        }
        else if (tool is "check" or "cross") tools.Children.Add(fontPoints);
        if (tool == "signature") ShowPad();
        if (tool is not ("redact" or "highlight" or "select")) tools.Children.Add(ink);
        if (tool is "pen" or "signature" or "freehand") tools.Children.Add(penPoints);
        if (tool == "redact")
        {
            tools.Children.Add(Note($"{info.GetProperty("redactions")} redactions across this document. Review every box before saving."));
            tools.Children.Add(ActionButton("Find words with OCR", () => { GoTo((int)Desk.Read); return Task.CompletedTask; }));
        }
        if (signing) AddReviewBox();
        else if (tool == "select" && info.GetProperty("fields").GetArrayLength() > 0)
            tools.Children.Add(ActionButton("Edit form fields", () => { GoTo((int)Desk.Fields); return Task.CompletedTask; }));
        BuildMarkEditor();
    }

    private Task LeaveToolAsync()
    {
        CancelMark();
        if (textArea != null)
        {
            textArea = null;
            editor = null;
        }
        return RunPaperAsync(() =>
        {
            selectedMark = -1;
            tool = "select";
            RefreshDesk();
            return Task.CompletedTask;
        });
    }

    private Task NextFieldAsync() => RunPaperAsync(async () =>
    {
        int page = PageIndex, index = selectedField + 1;
        while (index >= Pages[page].GetProperty("fields").GetInt32()) { page = (page + 1) % PageCount; index = 0; }
        await ShowFieldAsync(page, index);
    });

    private Control? fieldControl;
    private void BuildFields()
    {
        fieldControl = null;
        var fields = info.GetProperty("fields");
        int total = Pages.EnumerateArray().Sum(page => page.GetProperty("fields").GetInt32());
        tools.Children.Add(Heading($"Fields · {fields.GetArrayLength()} here, {total} total"));
        if (info.GetProperty("skipped").GetInt32() > 0)
            tools.Children.Add(Note($"{info.GetProperty("skipped")} unsupported or read-only fields in the document. Verify the preview."));
        if (fields.GetArrayLength() == 0)
        {
            tools.Children.Add(Note("This page has no editable fields. Use Fill & edit to place text or check marks, or choose another page."));
        }
        else
        {
            tools.Children.Add(Note("Click a blue outline or choose a name. Apply or move to another field to update every linked copy."));
            selectedField = Math.Clamp(selectedField, 0, fields.GetArrayLength() - 1);
            var choose = new ComboBox
            {
                Header = "Field on this page", HorizontalAlignment = HorizontalAlignment.Stretch,
                ItemsSource = fields.EnumerateArray().Select((item, i) => $"{i + 1} · {item.GetProperty("name")}").ToArray(),
                SelectedIndex = selectedField
            };
            choose.SelectionChanged += async (_, _) =>
            {
                if (choose.SelectedIndex < 0 || choose.SelectedIndex == selectedField) return;
                int next = choose.SelectedIndex;
                await GuardAsync(() => RunPaperAsync(() => ShowFieldAsync(PageIndex, next)));
                if (choose.IsLoaded && next != selectedField) choose.SelectedIndex = selectedField;
            };
            tools.Children.Add(choose);
            int index = selectedField;
            var field = fields[index];
            var spec = field.GetProperty("spec");
            var value = field.GetProperty("value").GetString() ?? "";
            if (field.GetProperty("required").GetBoolean()) tools.Children.Add(Note("Marked required by the form."));
            Func<string> read;
            switch (spec.GetProperty("kind").GetString())
            {
                case "text":
                    var text = new TextBox { Header = "Value", AcceptsReturn = spec.GetProperty("multiline").GetBoolean(),
                        Text = value, MaxLength = spec.GetProperty("limit").GetInt32(), TextWrapping = TextWrapping.Wrap, MaxHeight = 140 };
                    if (!text.AcceptsReturn)
                        text.KeyDown += async (_, args) =>
                        {
                            if (args.Key != VirtualKey.Enter) return;
                            args.Handled = true;
                            await GuardAsync(NextFieldAsync);
                        };
                    tools.Children.Add(text);
                    fieldControl = text;
                    read = () => text.Text.ReplaceLineEndings("\n");
                    break;
                case "choice":
                    var options = spec.GetProperty("options").EnumerateArray().ToArray();
                    var list = new ComboBox { Header = "Choice", ItemsSource = options.Select(item => item[1].GetString()).ToArray(),
                        SelectedIndex = Array.FindIndex(options, item => item[0].GetString() == value) };
                    tools.Children.Add(list);
                    fieldControl = list;
                    read = () => list.SelectedIndex >= 0 ? options[list.SelectedIndex][0].GetString() ?? "" : value;
                    break;
                default:
                    var on = spec.GetProperty("on").GetString() ?? "Yes";
                    var radio = spec.GetProperty("radio").GetBoolean();
                    Microsoft.UI.Xaml.Controls.Primitives.ToggleButton box = radio
                        ? new RadioButton { Content = $"Choose {on}" }
                        : new CheckBox { Content = "Checked" };
                    box.IsChecked = value == on;
                    tools.Children.Add(box);
                    fieldControl = box;
                    read = () => box.IsChecked == true ? on : !radio && value == on ? "Off" : value;
                    break;
            }
            string initial = read();
            editor = new(() => read() != initial, () => new { op = "field", index, value = read() });
            tools.Children.Add(Line(
                ActionButton("Apply", CommitEditorAsync, true),
                ActionButton("Reset", () => ApplyAsync(new { op = "field", index }, commit: false))));
        }
        if (total == 0) return;
        tools.Children.Add(ActionButton("Next field", NextFieldAsync));
        var query = new TextBox { Header = "Find field by name", Text = fieldQuery, MaxLength = 160 };
        query.TextChanged += (_, _) => fieldQuery = query.Text;
        var results = new ListView { MaxHeight = 190 };
        AutomationProperties.SetName(results, "Matching form fields in document order");
        tools.Children.Add(query);
        Task FindFieldsAsync() => RunPaperAsync(async () =>
        {
            fieldQuery = query.Text.Trim();
            var all = await CallAsync(new { op = "fields" });
            results.Items.Clear();
            foreach (var field in all.EnumerateArray())
            {
                var title = field.GetProperty("name").GetString() ?? "";
                if (!title.Contains(fieldQuery, StringComparison.OrdinalIgnoreCase)) continue;
                var changed = field.GetProperty("edited").GetBoolean() ? " · edited" : "";
                results.Items.Add(new TextBlock { Text = $"p. {field.GetProperty("page").GetInt32() + 1} · {title}\n{field.GetProperty("kind")}{changed}", Tag = field,
                    TextTrimming = TextTrimming.CharacterEllipsis });
            }
            if (results.Items.Count == 0) Notify("No matching fields.");
        }, commit: false);
        query.KeyDown += async (_, args) =>
        {
            if (args.Key != VirtualKey.Enter) return;
            args.Handled = true;
            await GuardAsync(FindFieldsAsync);
        };
        tools.Children.Add(ActionButton("Find fields", FindFieldsAsync));
        results.SelectionChanged += async (_, _) =>
        {
            if (results.SelectedItem is FrameworkElement { Tag: JsonElement selected })
                await GuardAsync(() => RunPaperAsync(() => ShowFieldAsync(selected.GetProperty("page").GetInt32(), selected.GetProperty("index").GetInt32())));
        };
        tools.Children.Add(results);
    }

    private string fieldQuery = "";
    private async Task ShowFieldAsync(int page, int index)
    {
        if (PageIndex != page) await DisplayAsync(await CallAsync(new { op = "go", index = page }));
        selectedField = index;
        RefreshDesk();
        FocusArea(info.GetProperty("fields")[index].GetProperty("area"));
        DispatcherQueue.TryEnqueue(() =>
        {
            if (activeMode == Desk.Fields && fieldControl is { IsLoaded: true } control)
                control.Focus(FocusState.Keyboard);
        });
    }

    private void BuildPageList()
    {
        var pages = new ListView { MaxHeight = 292, CanReorderItems = true, CanDragItems = true, AllowDrop = true,
            IsItemClickEnabled = true, SelectionMode = ListViewSelectionMode.Single };
        AutomationProperties.SetName(pages, "Document page order. Drag a page to reorder.");
        for (int n = 0; n < PageCount; n++)
        {
            var page = Pages[n];
            var source = page.GetProperty("source");
            var thumb = new Image { Width = 59, Height = 71, Stretch = Microsoft.UI.Xaml.Media.Stretch.Uniform };
            int index = n;
            thumb.Loaded += async (_, _) =>
            {
                if (thumb.Source != null) return;
                await GuardAsync(async () =>
                {
                    if (!thumb.IsLoaded || activeMode != Desk.Pages || !HasPdf) return;
                    var data = await CallAsync(new { op = "thumbnail", index });
                    if (thumb.IsLoaded) thumb.Source = await DecodePageAsync(data);
                });
            };
            var name = source.ValueKind == JsonValueKind.Null ? "Blank" : $"Original {source.GetInt32() + 1}";
            var caption = Note($"{n + 1} · {name}\n{page.GetProperty("turn").GetInt32() * 90}° · {page.GetProperty("marks")} marks");
            caption.VerticalAlignment = VerticalAlignment.Center;
            var item = Line(thumb, caption);
            item.Tag = n;
            pages.Items.Add(item);
        }
        pages.SelectedIndex = PageIndex;
        pages.ItemClick += async (_, args) =>
        {
            if (args.ClickedItem is FrameworkElement { Tag: int index } && index != PageIndex)
                await GuardAsync(() => GoPageAsync(index));
        };
        pages.DoubleTapped += (_, _) => GoTo((int)Desk.Edit);
        pages.KeyDown += async (_, args) =>
        {
            if (args.Key != VirtualKey.Enter || processing || pages.SelectedItem is not FrameworkElement { Tag: int index }) return;
            args.Handled = true;
            await GuardAsync(async () =>
            {
                if (PageIndex != index) await GoPageAsync(index);
                GoTo((int)Desk.Edit);
            });
        };
        pages.DragItemsCompleted += async (_, args) =>
        {
            if (args.Items.FirstOrDefault() is not FrameworkElement { Tag: int from } item) return;
            int target = pages.Items.IndexOf(item);
            if (target >= 0 && from != target) await GuardAsync(() => ApplyAsync(new { op = "move", from, target }));
        };
        pages.Loaded += (_, _) => { if (pages.SelectedItem != null) pages.ScrollIntoView(pages.SelectedItem); };
        tools.Children.Add(Note("Drag to reorder. Double-click the current page to edit."));
        tools.Children.Add(pages);
    }

    private void BuildPageTools()
    {
        tools.Children.Add(Heading($"{PageWidth:0.#} × {PageHeight:0.#} pt"));
        BuildPageList();
        tools.Children.Add(Line(
            ActionButton("Rotate left", () => ApplyAsync(new { op = "rotate", clockwise = false })),
            ActionButton("Rotate right", () => ApplyAsync(new { op = "rotate", clockwise = true }))));
        var target = new NumberBox { Header = "Position", Minimum = 1, Maximum = PageCount, Value = PageIndex + 1, Width = 104 };
        var move = ActionButton("Move here", () => ApplyAsync(new { op = "move", target = (int)target.Value - 1 }));
        move.VerticalAlignment = VerticalAlignment.Bottom;
        tools.Children.Add(Line(target, move));
        var earlier = ActionButton("Earlier", () => ApplyAsync(new { op = "move", target = PageIndex - 1 }));
        var later = ActionButton("Later", () => ApplyAsync(new { op = "move", target = PageIndex + 1 }));
        earlier.IsEnabled = PageIndex > 0;
        later.IsEnabled = PageIndex + 1 < PageCount;
        tools.Children.Add(Line(earlier, later));
        var size = new ComboBox { Header = "Blank sheet size", ItemsSource = new[] { "Same size", "A4", "US Letter" }, SelectedIndex = 0 };
        tools.Children.Add(size);
        tools.Children.Add(Line(ActionButton("Duplicate", () => ApplyAsync(new { op = "duplicate" })),
            ActionButton("Add blank", () => ApplyAsync(new { op = "blank", paper = size.SelectedItem?.ToString() }))));
        tools.Children.Add(Line(ActionButton("Reverse order", () => ApplyAsync(new { op = "reverse" })),
            ActionButton("Delete", async () =>
            {
                if (await ConfirmAsync($"Delete page {PageIndex + 1}?", "Remove it from this copy only.", "Delete"))
                    await ApplyAsync(new { op = "remove" });
            })));
        tools.Children.Add(ActionButton("Stamp page numbers", () => ApplyAsync(new { op = "number" })));
        tools.Children.Add(Note("Number pages after arranging them. Numbers are ordinary marks, not automatic counters."));
    }

    private async Task<string?> NewPathAsync(string name, string extension)
    {
        name = name.Trim();
        if (name.Length == 0 || name.IndexOfAny(Path.GetInvalidFileNameChars()) >= 0 || name.EndsWith('.'))
            throw new InvalidOperationException("Enter a file name without a path or trailing period.");
        if (!name.EndsWith(extension, StringComparison.OrdinalIgnoreCase)) name += extension;
        return await OpenFolderAsync() is string folder ? Path.Combine(folder, name) : null;
    }

    private void BuildExport()
    {
        if (wording.Text.Length > 0)
        {
            tools.Children.Add(Heading("Text not yet placed"));
            tools.Children.Add(Note("Place your draft on the page or discard it before saving."));
            tools.Children.Add(ActionButton("Review draft", () =>
            {
                GoTo((int)Desk.Edit);
                tool = "text";
                RefreshDesk();
                return Task.CompletedTask;
            }, true));
            tools.Children.Add(ActionButton("Discard text…", async () =>
            {
                if (!await ConfirmAsync("Discard this text?", "This text has not been placed on a page.", "Discard")) return;
                wording.Text = "";
                RefreshDesk();
            }));
            return;
        }
        int reviewed = info.GetProperty("redactions").GetInt32();
        bool canForm = info.GetProperty("canForm").GetBoolean();
        tools.Children.Add(Heading($"{PageCount} pages · {reviewed} redactions"));
        AddReviewBox();
        var form = new CheckBox { Content = "Keep interactive fields", IsEnabled = canForm };
        var resolution = new ComboBox { Header = "Flat PDF resolution", ItemsSource = new[] { "120 dpi", "180 dpi", "240 dpi", "300 dpi" }, SelectedIndex = 1 };
        var description = Note("A flat copy contains only page images. Text, links, fields and digital certificates are not preserved.");
        form.Checked += (_, _) =>
        {
            resolution.IsEnabled = false;
            description.Text = "Interactive copies preserve other original content, including potentially sensitive hidden data.";
        };
        form.Unchecked += (_, _) =>
        {
            resolution.IsEnabled = true;
            description.Text = "A flat copy contains only page images. Text, links, fields and digital certificates are not preserved.";
        };
        tools.Children.Add(form);
        if (!canForm) tools.Children.Add(Note("Interactive export requires only field changes, on the original unsigned pages."));
        tools.Children.Add(description);
        tools.Children.Add(resolution);
        tools.Children.Add(copyName);
        tools.Children.Add(ActionButton("Choose folder and save…", () => RunPaperAsync(async () =>
        {
            if (reviewed > 0 && !await ConfirmAsync("Reviewed every redaction?",
                $"All {reviewed} boxes will be baked into a new image-only PDF. Check repeated information and everything visible outside the boxes. Your original is not redacted.", "Save flat copy")) return;
            if (await NewPathAsync(copyName.Text, ".pdf") is not string path) return;
            var result = await PaperTaskAsync(new { op = "save", path, reviewed, background = true,
                format = form.IsChecked == true ? "form" : "flat", dpi = 120 + resolution.SelectedIndex * 60 }, "Building copy");
            if (result == null) return;
            dirty = false;
            RefreshDesk();
            Notify($"Saved {path}. Review the new PDF before sharing.", InfoBarSeverity.Success);
        }), true));
        tools.Children.Add(Note("Existing files are never replaced. Closing the window discards the editing session."));
    }
}
