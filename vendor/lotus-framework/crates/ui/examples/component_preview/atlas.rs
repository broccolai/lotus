use lotus_framework_ui::iced::Size;
use lotus_framework_ui::iced::window::Screenshot;

const GUTTER: usize = 8;
const BACKGROUND: [u8; 4] = [21, 25, 31, 255];

#[derive(Default)]
pub struct AtlasRow(Vec<(Screenshot, Screenshot)>);

impl AtlasRow {
    pub fn push(&mut self, caption: Screenshot, image: Screenshot) {
        self.0.push((caption, image));
    }

    fn width(&self) -> usize {
        self.0
            .iter()
            .map(|(_, image)| extent(image.size.width) + GUTTER)
            .sum()
    }

    fn height(&self) -> usize {
        self.0
            .iter()
            .map(|(caption, image)| extent(caption.size.height + image.size.height))
            .max()
            .unwrap_or_default()
    }
}

#[derive(Default)]
pub struct Atlas(Vec<AtlasRow>);

impl Atlas {
    pub fn push(&mut self, row: AtlasRow) {
        self.0.push(row);
    }

    pub fn finish(self, scale: u8) -> Screenshot {
        let width = self.0.iter().map(AtlasRow::width).max().unwrap_or_default();
        let height = GUTTER
            + self
                .0
                .iter()
                .map(|row| row.height() + GUTTER)
                .sum::<usize>();
        let mut pixels = BACKGROUND.repeat(width * height);
        let mut y = GUTTER;
        for row in self.0 {
            let height = row.height();
            let mut x = 0;
            for (label, image) in row.0 {
                paste(&mut pixels, width, x, y, &label);
                paste(&mut pixels, width, x, y + extent(label.size.height), &image);
                x += extent(image.size.width) + GUTTER;
            }
            y += height + GUTTER;
        }
        let width = u32::try_from(width).expect("atlas fits the PNG width limit");
        let height = u32::try_from(height).expect("atlas fits the PNG height limit");
        Screenshot::new(pixels, Size::new(width, height), f32::from(scale) / 100.0)
    }
}

fn extent(pixels: u32) -> usize {
    usize::try_from(pixels).expect("PNG dimensions fit address space")
}

fn paste(pixels: &mut [u8], width: usize, x: usize, y: usize, source: &Screenshot) {
    let stride = extent(source.size.width) * 4;
    for (index, row) in source.rgba.chunks_exact(stride).enumerate() {
        let offset = ((y + index) * width + x) * 4;
        pixels[offset..offset + stride].copy_from_slice(row);
    }
}
