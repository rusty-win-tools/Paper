using System.Text.Json;
using Microsoft.UI;
using Microsoft.UI.Xaml;
using Microsoft.UI.Xaml.Controls;
using Microsoft.UI.Xaml.Media;
using Windows.ApplicationModel.DataTransfer;
using Windows.System;

namespace RustyPreview;

public sealed partial class MainWindow
{
    private JsonElement reading;
    private JsonElement[] hits = [];
    private int hit;
    private bool unsavedText;
    private readonly StackPanel searchResults = new() { Spacing = 8 };

    private void SetupReader()
    {
        searchText.TextChanged += (_, _) => ClearSearch();
        searchText.KeyDown += async (_, e) =>
        {
            if (e.Key != VirtualKey.Enter) return;
            e.Handled = true;
            await GuardAsync(FindAsync);
        };
    }

    private async Task<JsonElement?> PaperTaskAsync(object request, string title)
    {
        progressLabel.Text = title + "…";
        var result = await CallAsync(request);
        cancelTask.Visibility = Visibility.Visible;
        while (result.GetProperty("busy").GetBoolean())
        {
            if (result.TryGetProperty("page", out var page) && cancelTask.Visibility == Visibility.Visible)
                progressLabel.Text = $"{title} · {page} of {result.GetProperty("count")}";
            await Task.Delay(120);
            result = await CallAsync(new { op = "progress" });
        }
        cancelTask.Visibility = Visibility.Collapsed;
        if (!result.TryGetProperty("cancelled", out var cancelled) || !cancelled.GetBoolean()) return result;
        Notify("Stopped. No new results were published.");
        return null;
    }

    private void SetReading(JsonElement data)
    {
        reading = data;
        recognized.Text = data.GetProperty("text").GetString() ?? "";
        if (data.GetProperty("count").GetInt32() == 0) unsavedText = false;
    }

    private Task ReadTextAsync(bool all) => RunPaperAsync(async () =>
    {
        var language = recognitionLanguage.SelectedIndex > 0 ? recognitionLanguage.SelectedItem?.ToString() : "";
        var result = await PaperTaskAsync(new { op = "read", language, all, background = true }, "Reading text");
        if (result is not JsonElement data) return;
        ClearSearch();
        SetReading(data);
        unsavedText = true;
        RefreshDesk();
        Notify($"Read {(all ? PageCount : 1)} page(s) with {data.GetProperty("language")}. Check recognition before sharing.");
    });

    private void BuildReader()
    {
        int count = reading.GetProperty("count").GetInt32();
        tools.Children.Add(Row(Heading("Windows OCR"), new Grid(), RustyUi.Badge($"{count} / {PageCount} pages")));
        tools.Children.Add(Note("Read rendered pages on this PC, including edits and redactions. Editing a page clears only its own recognized text."));
        tools.Children.Add(recognitionLanguage);
        tools.Children.Add(RustyUi.Toolbar(ActionButton("Read page", () => ReadTextAsync(false), true),
            ActionButton("Read all", () => ReadTextAsync(true))));
        if (count > 0) tools.Children.Add(Note("Check the recognized text for errors before sharing."));
        tools.Children.Add(searchText);
        tools.Children.Add(ActionButton("Find words", FindAsync));
        tools.Children.Add(searchResults);
        if (count == 0)
        {
            tools.Children.Add(RustyUi.Empty("\uE721", "No pages read yet", "Read a page to search, copy or redact its text."));
            return;
        }
        if (reading.GetProperty("language").GetString() is string language)
        {
            tools.Children.Add(Heading($"Page {PageIndex + 1} · {language}"));
            if (recognized.Text.Length == 0) tools.Children.Add(Note("No text found. Check the language and orientation."));
            else
            {
                tools.Children.Add(recognized);
                tools.Children.Add(ActionButton("Copy page text", () =>
                {
                    var data = new DataPackage();
                    data.SetText(recognized.Text);
                    Clipboard.SetContent(data);
                    Notify("Copied this page’s text.");
                    return Task.CompletedTask;
                }));
            }
        }
        else tools.Children.Add(Note("Read this page to see its text."));
        tools.Children.Add(Heading("Export text"));
        tools.Children.Add(Note($"Only the {count} recognized pages are saved, in document order with page breaks."));
        var textName = new TextBox { Header = "New text file (without .txt)", Text = $"{Path.GetFileNameWithoutExtension(FileName)} - OCR", MaxLength = 180 };
        tools.Children.Add(textName);
        tools.Children.Add(ActionButton("Save text to folder…", () => RunPaperAsync(async () =>
        {
            if (await NewPathAsync(textName.Text, ".txt") is not string path) return;
            await CallAsync(new { op = "save_text", path });
            unsavedText = false;
            Notify($"Saved text to {path}", InfoBarSeverity.Success);
        })));
    }

    private void ClearSearch()
    {
        hits = [];
        hit = 0;
        searchResults.Children.Clear();
        if (activeMode == Desk.Read) overlay.Children.Clear();
    }

    private Task FindAsync() => RunPaperAsync(async () =>
    {
        ClearSearch();
        var result = await CallAsync(new { op = "find", query = searchText.Text });
        hits = result.EnumerateArray().ToArray();
        if (hits.Length == 0)
        {
            searchResults.Children.Add(Note("No matches on the pages already read."));
            return;
        }
        var position = Label("");
        async Task ShowAsync(int index)
        {
            hit = (index + hits.Length) % hits.Length;
            int n = hits[hit].GetProperty("page").GetInt32();
            if (n != PageIndex) await DisplayAsync(await CallAsync(new { op = "go", index = n }));
            position.Text = $"{hit + 1}/{hits.Length} · p. {n + 1}";
            if (activeMode == Desk.Read) FocusArea(hits[hit].GetProperty("area"));
        }
        var before = IconButton("\uE76B", "Previous match");
        var after = IconButton("\uE76C", "Next match");
        before.Click += async (_, _) => await GuardAsync(() => RunPaperAsync(() => ShowAsync(hit - 1)));
        after.Click += async (_, _) => await GuardAsync(() => RunPaperAsync(() => ShowAsync(hit + 1)));
        searchResults.Children.Add(Row(before, position, after));
        searchResults.Children.Add(ActionButton("Show match", () => RunPaperAsync(() => ShowAsync(hit))));
        searchResults.Children.Add(Note("Partial matches select whole words. Check the proposed areas manually."));
        searchResults.Children.Add(RustyUi.Toolbar(ActionButton("Redact one", () => EditHitsAsync(false)),
            ActionButton("Redact all", () => EditHitsAsync(true))));
        var replacement = new TextBox { Header = "Correction (not a redaction)", AcceptsReturn = true,
            MaxLength = 4000, TextWrapping = TextWrapping.Wrap, MaxHeight = 120 };
        searchResults.Children.Add(replacement);
        searchResults.Children.Add(ActionButton("Replace this area", () => EditHitsAsync(false, replacement.Text.ReplaceLineEndings("\n"))));
        await ShowAsync(0);
    });

    private Task EditHitsAsync(bool all, string? replacement = null) => RunPaperAsync(async () =>
    {
        if (hits.Length == 0) throw new InvalidOperationException("Find the words again.");
        if (replacement == null && !await ConfirmAsync("Redact matched words?",
            $"Add {(all ? hits.Length : 1)} black box(es)? OCR can miss or misplace words. Check every box before saving.", "Add boxes")) return;
        int? selected = all ? null : hit;
        var result = await CallAsync(new { op = "redact_matches", query = searchText.Text,
            hit = selected, expected = hits.Length, replacement });
        ClearSearch();
        await DisplayAsync(result, result.GetProperty("info").GetProperty("marks").GetArrayLength() - 1);
        if (replacement != null) GoTo((int)Desk.Edit);
        else Notify("Review all redactions before saving. Only an exported flat copy permanently removes content.");
    });

    private void DrawHits()
    {
        for (int i = 0; i < hits.Length; i++)
        {
            if (hits[i].GetProperty("page").GetInt32() != PageIndex) continue;
            var area = hits[i].GetProperty("area");
            var box = new Border
            {
                Width = area[2].GetDouble() * surface.Width / PageWidth,
                Height = area[3].GetDouble() * surface.Height / PageHeight,
                Background = new SolidColorBrush(Windows.UI.Color.FromArgb(110, 255, 184, 0)),
                BorderBrush = new SolidColorBrush(Colors.Maroon), BorderThickness = new Thickness(i == hit ? 2 : 0),
                IsHitTestVisible = false
            };
            Canvas.SetLeft(box, area[0].GetDouble() * surface.Width / PageWidth);
            Canvas.SetTop(box, area[1].GetDouble() * surface.Height / PageHeight);
            overlay.Children.Add(box);
        }
    }
}
