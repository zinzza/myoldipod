//! 아이팟에 있는 곡의 제목, 아티스트, 앨범을 고치는 창.

use eframe::egui::{self, RichText, Ui, vec2};
use ipod_core::{SongEdit, SongEntry, plural, tr, trf};

use crate::app::App;
use crate::backup_view;
use crate::theme::{self, icon};

/// 고치는 중인 곡들과 입력한 글.
pub struct TagEditor {
    songs: Vec<i64>,
    /// 여러 곡의 제목은 한꺼번에 고치지 않는다.
    title: Option<Field>,
    artist: Field,
    album: Field,
    album_artist: Field,
    /// 창을 열면 첫 칸에 바로 적을 수 있게 한다.
    needs_focus: bool,
}

struct Field {
    /// 고치기 전의 값. 곡마다 다르면 `None`.
    original: Option<String>,
    text: String,
}

impl Field {
    fn new<'a>(mut values: impl Iterator<Item = &'a str>) -> Self {
        let first = values.next().unwrap_or_default();
        let original = values.all(|value| value == first).then(|| first.to_owned());
        Self {
            text: original.clone().unwrap_or_default(),
            original,
        }
    }

    /// 바꾼 값. 곡마다 다르던 칸은 글을 적어야 바꾼 것으로 본다.
    fn changed(&self) -> Option<String> {
        let text = self.text.trim();
        let original = self.original.as_deref().unwrap_or_default();
        (text != original.trim()).then(|| text.to_owned())
    }

    fn show(&mut self, ui: &mut Ui, label: &str, hint: &str) -> egui::Response {
        let label = ui.label(RichText::new(label).small().weak());
        let hint = match self.original {
            None => tr!("Different for each song", "곡마다 다름"),
            Some(_) => hint,
        };
        let edit = egui::TextEdit::singleline(&mut self.text)
            .id_salt(label.id)
            .hint_text(hint.to_owned())
            .margin(vec2(9.0, 6.0))
            .desired_width(f32::INFINITY);
        let edit = ui.add(edit).labelled_by(label.id);
        ui.add_space(3.0);
        edit
    }
}

impl TagEditor {
    /// 곡이 없으면 `None`.
    pub fn new(songs: &[&SongEntry]) -> Option<Self> {
        let first = songs.first()?;
        let field = |value: fn(&SongEntry) -> &Option<String>| {
            Field::new(
                songs
                    .iter()
                    .map(|song| value(song).as_deref().unwrap_or("")),
            )
        };
        Some(Self {
            songs: songs.iter().map(|song| song.id).collect(),
            title: (songs.len() == 1).then(|| Field::new([&first.title[..]].into_iter())),
            artist: field(|song| &song.artist),
            album: field(|song| &song.album),
            album_artist: field(|song| &song.album_artist),
            needs_focus: true,
        })
    }

    pub fn songs(&self) -> &[i64] {
        &self.songs
    }

    pub fn edit(&self) -> SongEdit {
        SongEdit {
            title: self.title.as_ref().and_then(Field::changed),
            artist: self.artist.changed(),
            album: self.album.changed(),
            album_artist: self.album_artist.changed(),
        }
    }

    fn can_save(&self) -> bool {
        let has_title = |title: &Field| !title.text.trim().is_empty();
        self.title.as_ref().is_none_or(has_title) && self.edit() != SongEdit::default()
    }

    /// (저장, 취소)를 눌렀는지.
    fn show(&mut self, ui: &mut Ui, keep_backup: &mut bool) -> (bool, bool) {
        ui.set_width(430.0);
        ui.spacing_mut().item_spacing.y = 4.0;
        let count = self.songs.len();
        let songs = plural(count, "song");
        ui.heading(match count {
            1 => tr!("Edit song info", "곡 정보 고치기").to_owned(),
            _ => trf!("Edit info of {songs}", "{count}곡의 정보 고치기"),
        });
        ui.add_space(8.0);
        let mut entered = false;
        let mut show = |field: &mut Field, label: &str, hint: &str| {
            let edit = field.show(ui, label, hint);
            if std::mem::take(&mut self.needs_focus) {
                edit.request_focus();
            }
            entered |= edit.lost_focus() && ui.input(|input| input.key_pressed(egui::Key::Enter));
        };
        if let Some(title) = &mut self.title {
            show(title, tr!("Title", "제목"), "");
        }
        show(&mut self.artist, tr!("Artist", "아티스트"), "");
        show(&mut self.album, tr!("Album", "앨범"), "");
        let artist = match self.artist.text.trim() {
            "" => tr!("Same as artist", "아티스트와 같음").to_owned(),
            artist => artist.to_owned(),
        };
        let label = tr!("Album artist", "앨범 아티스트");
        show(&mut self.album_artist, label, &artist);
        ui.label(
            RichText::new(tr!(
                "Changes how the iPod lists the songs. The music files stay as they are.",
                "아이팟에 보이는 정보만 바꿉니다. 음악 파일은 그대로입니다."
            ))
            .small()
            .weak(),
        );
        ui.add_space(4.0);
        backup_view::choice(ui, keep_backup);
        let can_save = self.can_save();
        let save = theme::primary_button(tr!("Save to iPod", "아이팟에 저장")).icon(icon::SAVE);
        let (saved, cancelled) = theme::modal_buttons_if(ui, can_save, save, tr!("Cancel", "취소"));
        (saved || entered && can_save, cancelled)
    }
}

pub fn show(app: &mut App, ctx: &egui::Context) {
    let mut keep = app.keeps_backup();
    let Some(editor) = &mut app.tag_editor else {
        return;
    };
    let modal = theme::modal(ctx, "edit-tags").show(ctx, |ui| editor.show(ui, &mut keep));
    let (saved, cancelled) = modal.inner;
    app.set_keeps_backup(keep);
    if saved {
        app.save_tags();
    } else if cancelled || modal.should_close() {
        app.tag_editor = None;
    }
}
