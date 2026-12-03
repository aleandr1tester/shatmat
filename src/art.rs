//! Рисование «сумеречной» доски, фигур и шашек.
//!
//! Фигуры рисуются векторами, а не картинками: так они остаются резкими на
//! любом размере доски и не зависят от установленных шрифтов.
//!
//! Внутри фигуры работает нормированная система координат: (0, 0) — левый
//! верхний угол квадрата 1×1, (1, 1) — правый нижний, (0.5, 0.5) — центр.
//! Функция `u` переводит её в пиксели, все контуры ниже заданы именно так.
//!
//! Палитр две — тёплая шахматная и холодная шашечная (`Palette`). При смене
//! фазы они не подменяются мгновенно, а смешиваются (`blend`): переход
//! должен выглядеть как сумерки, а не как переключение темы.

use eframe::egui::{self, Align2, Color32, FontId, Painter, Pos2, Rect, Stroke, StrokeKind};

use crate::game::{Kind, Phase, Side};

// ---------------------------------------------------------------------------
// Палитра
// ---------------------------------------------------------------------------

/// Цвета одного состояния доски.
///
/// Поля сгруппированы по смыслу: `bg_top`/`bg_bottom` — фон с градиентом,
/// `square_light`/`square_dark` — клетки, `white_*`/`black_*` — заливка
/// и обводка фигур, `text`/`text_dim` — надписи, `danger` — подсказки
/// об опасности (шах, взятие короля).
#[derive(Clone, Copy)]
pub struct Palette {
    pub bg_top: Color32,
    pub bg_bottom: Color32,
    pub accent: Color32,
    /// Второй акцент: контуры и обводки. По умолчанию совпадает с `accent`,
    /// а в сумерках отличается — золотой текст и голубой контур (вариант D).
    pub accent2: Color32,
    pub square_light: Color32,
    pub square_dark: Color32,
    pub frame: Color32,
    pub text: Color32,
    pub text_dim: Color32,
    pub white_fill: Color32,
    pub white_line: Color32,
    pub black_fill: Color32,
    pub black_line: Color32,
    pub danger: Color32,
}

impl Palette {
    /// Тёплая палитра шахмат: песочные клетки, золотой акцент.
    pub fn chess() -> Self {
        Palette {
            bg_top: Color32::from_rgb(13, 13, 22),
            bg_bottom: Color32::from_rgb(30, 19, 31),
            accent: Color32::from_rgb(232, 179, 106),
            accent2: Color32::from_rgb(232, 179, 106),
            square_light: Color32::from_rgb(233, 219, 195),
            square_dark: Color32::from_rgb(122, 90, 72),
            frame: Color32::from_rgb(21, 19, 33),
            text: Color32::from_rgb(240, 231, 217),
            text_dim: Color32::from_rgb(156, 146, 166),
            white_fill: Color32::from_rgb(246, 235, 214),
            white_line: Color32::from_rgb(32, 24, 18),
            black_fill: Color32::from_rgb(24, 28, 43),
            black_line: Color32::from_rgb(238, 212, 168),
            danger: Color32::from_rgb(235, 106, 106),
        }
    }

    /// Холодная палитра шашек: синеватые клетки, бирюзовый акцент.
    pub fn checkers() -> Self {
        Palette {
            bg_top: Color32::from_rgb(10, 16, 24),
            bg_bottom: Color32::from_rgb(15, 30, 38),
            accent: Color32::from_rgb(111, 217, 229),
            accent2: Color32::from_rgb(111, 217, 229),
            square_light: Color32::from_rgb(206, 214, 229),
            square_dark: Color32::from_rgb(72, 84, 112),
            frame: Color32::from_rgb(13, 22, 30),
            text: Color32::from_rgb(226, 240, 241),
            text_dim: Color32::from_rgb(140, 158, 168),
            white_fill: Color32::from_rgb(240, 231, 209),
            white_line: Color32::from_rgb(58, 46, 33),
            black_fill: Color32::from_rgb(24, 32, 45),
            black_line: Color32::from_rgb(169, 206, 214),
            danger: Color32::from_rgb(235, 116, 116),
        }
    }

    /// Палитра фазы без смешивания — для статичных элементов интерфейса.
    pub fn for_phase(phase: Phase) -> Self {
        match phase {
            Phase::Chess => Palette::chess(),
            Phase::Checkers => Palette::checkers(),
        }
    }
}

/// Линейно смешивает два цвета: `t = 0` даёт `a`, `t = 1` — `b`.
///
/// Каналы интерполируются независимо, включая альфу: иначе полупрозрачные
/// элементы при переходе между палитрами становились бы непрозрачными.
pub fn mix(a: Color32, b: Color32, t: f32) -> Color32 {
    let t = t.clamp(0.0, 1.0);
    let f = |x: u8, y: u8| (x as f32 + (y as f32 - x as f32) * t).round() as u8;
    Color32::from_rgba_unmultiplied(
        f(a.r(), b.r()),
        f(a.g(), b.g()),
        f(a.b(), b.b()),
        f(a.a(), b.a()),
    )
}

/// Смешивает две палитры целиком — так анимируется смена сумерек.
///
/// Вызывается каждый кадр с текущим прогрессом перехода, поэтому не должен
/// ничего кэшировать: 13 поэлементных `mix` дешевле, чем хранение
/// промежуточных палитр.
pub fn blend(a: Palette, b: Palette, t: f32) -> Palette {
    Palette {
        bg_top: mix(a.bg_top, b.bg_top, t),
        bg_bottom: mix(a.bg_bottom, b.bg_bottom, t),
        accent: mix(a.accent, b.accent, t),
        accent2: mix(a.accent2, b.accent2, t),
        square_light: mix(a.square_light, b.square_light, t),
        square_dark: mix(a.square_dark, b.square_dark, t),
        frame: mix(a.frame, b.frame, t),
        text: mix(a.text, b.text, t),
        text_dim: mix(a.text_dim, b.text_dim, t),
        white_fill: mix(a.white_fill, b.white_fill, t),
        white_line: mix(a.white_line, b.white_line, t),
        black_fill: mix(a.black_fill, b.black_fill, t),
        black_line: mix(a.black_line, b.black_line, t),
        danger: mix(a.danger, b.danger, t),
    }
}

/// Полупрозрачная версия цвета.
///
/// Цвет и альфа перемножаются вручную и подаются как premultiplied: egui
/// ждёт именно такие значения, а `from_rgba_unmultiplied` привёл бы
/// к двойному умножению и более светлому слою.
pub fn alpha(c: Color32, a: f32) -> Color32 {
    // Прозрачность считаем в гамма-пространстве (как в CSS): иначе egui
    // перемножает цвет в линейном пространстве и полупрозрачные слои
    // выглядят намного светлее задуманного.
    let a = a.clamp(0.0, 1.0);
    let av = (a * 255.0).round() as u8;
    Color32::from_rgba_premultiplied(
        (c.r() as f32 * a).round() as u8,
        (c.g() as f32 * a).round() as u8,
        (c.b() as f32 * a).round() as u8,
        av,
    )
}

/// Сглаживание по краям (smoothstep): убирает рывок в начале и в конце
/// анимации, оставляя середину быстрой.
pub fn smooth(t: f32) -> f32 {
    let t = t.clamp(0.0, 1.0);
    t * t * (3.0 - 2.0 * t)
}

// ---------------------------------------------------------------------------
// Базовые фигуры
// ---------------------------------------------------------------------------

/// Вертикальный градиент из 48 полос.
///
/// У egui нет нативного градиента, поэтому фон собирается из полос. Каждая
/// следующая начинается на 0.8 px выше конца предыдущей: без перекрытия
/// между полосами появляются светлые щели при дробном масштабировании.
pub fn gradient(painter: &Painter, rect: Rect, top: Color32, bottom: Color32) {
    let steps = 48;
    for i in 0..steps {
        let t0 = i as f32 / steps as f32;
        let t1 = (i + 1) as f32 / steps as f32;
        let y0 = rect.top() + rect.height() * t0;
        let y1 = rect.top() + rect.height() * t1 + 0.8;
        let c = mix(top, bottom, (t0 + t1) * 0.5);
        painter.rect_filled(
            Rect::from_min_max(Pos2::new(rect.left(), y0), Pos2::new(rect.right(), y1)),
            0.0,
            c,
        );
    }
}

/// Скруглённый прямоугольник с обводкой внутри границ.
pub fn rr(painter: &Painter, rect: Rect, radius: f32, fill: Color32, stroke: Stroke) {
    painter.rect(rect, radius, fill, stroke, StrokeKind::Inside);
}

/// Мягкое свечение: пять концентрических кругов с убывающей прозрачностью.
///
/// Радиус уменьшается, а альфа падает от слоя к слою — получается плавное
/// затухание без размытия, которое пришлось бы считать попиксельно.
pub fn glow_dot(painter: &Painter, center: Pos2, radius: f32, color: Color32, strength: f32) {
    for i in 0..5 {
        let t = i as f32 / 5.0;
        let r = radius * (1.0 - t * 0.55);
        painter.circle_filled(center, r, alpha(color, strength * (0.18 - t * 0.03)));
    }
}

/// Искра-крестик с точкой в центре — вспышка при взятии фигуры.
///
/// При почти нулевой прозрачности не рисуется вовсе: искр на доске может
/// быть много, и лишние вызовы painter заметны.
pub fn sparkle(painter: &Painter, center: Pos2, size: f32, color: Color32, a: f32) {
    let a = a.clamp(0.0, 1.0);
    if a <= 0.01 {
        return;
    }
    painter.line_segment(
        [
            Pos2::new(center.x - size, center.y),
            Pos2::new(center.x + size, center.y),
        ],
        Stroke::new(1.0_f32, alpha(color, a * 0.9)),
    );
    painter.line_segment(
        [
            Pos2::new(center.x, center.y - size),
            Pos2::new(center.x, center.y + size),
        ],
        Stroke::new(1.0_f32, alpha(color, a * 0.9)),
    );
    painter.circle_filled(center, size * 0.22, alpha(Color32::WHITE, a * 0.8));
}

/// Текст с увеличенным межбуквенным интервалом.
///
/// Рисуется по одной букве, потому что у egui нет letter-spacing. Возвращает
/// фактическую ширину: по ней вызывающий код центрирует надпись и рисует
/// подчёркивание. Строка проходит через каталог переводов, как и `text`.
pub fn spaced_text(
    painter: &Painter,
    pos: Pos2,
    text: &str,
    size: f32,
    color: Color32,
    spacing: f32,
) -> f32 {
    let font = FontId::proportional(size);
    let text = crate::i18n::tr_owned(text.to_string());
    let mut x = pos.x;
    for ch in text.chars() {
        let galley = painter.layout_no_wrap(ch.to_string(), font.clone(), color);
        painter.galley(Pos2::new(x, pos.y), galley.clone(), color);
        x += galley.size().x + spacing;
    }
    x - pos.x
}

// ---------------------------------------------------------------------------
// Шахматные фигуры
// ---------------------------------------------------------------------------

/// Переводит нормированную координату (0..1) в пиксели вокруг `center`.
///
/// (0.5, 0.5) — центр фигуры, `size` — сторона квадрата, в который она
/// вписана. Все контуры ниже заданы в этих координатах, поэтому масштаб
/// фигуры меняется одной переменной. Параметр `painter` не нужен, но
/// сохранён ради единой сигнатуры с остальными помощниками рисования.
fn u(_painter: &Painter, center: Pos2, size: f32, x: f32, y: f32) -> Pos2 {
    Pos2::new(
        center.x + (x - 0.5) * size,
        center.y + (y - 0.5) * size,
    )
}

/// Залитый прямоугольник в нормированных координатах.
///
/// Толщина обводки — 2.1% размера фигуры, но не меньше 0.8 px: на маленькой
/// доске фиксированная доля иначе давала бы исчезающую линию.
fn fill_rect(
    painter: &Painter,
    center: Pos2,
    size: f32,
    x0: f32,
    y0: f32,
    x1: f32,
    y1: f32,
    radius: f32,
    fill: Color32,
    line: Color32,
    a: f32,
) {
    let rect = Rect::from_min_max(u(painter, center, size, x0, y0), u(painter, center, size, x1, y1));
    let w = (size * 0.021).max(0.8);
    painter.rect(
        rect,
        radius * size,
        alpha(fill, a),
        Stroke::new(w, alpha(line, a * 0.9)),
        StrokeKind::Inside,
    );
}

/// Залитый круг в нормированных координатах.
fn fill_circle(
    painter: &Painter,
    center: Pos2,
    size: f32,
    x: f32,
    y: f32,
    r: f32,
    fill: Color32,
    line: Color32,
    a: f32,
) {
    let c = u(painter, center, size, x, y);
    let w = (size * 0.021).max(0.8);
    painter.circle(
        c,
        r * size,
        alpha(fill, a),
        Stroke::new(w, alpha(line, a * 0.9)),
    );
}

/// Залитый выпуклый многоугольник в нормированных координатах.
///
/// Используется выпуклый вариант: все контуры фигур выпуклые по построению,
/// поэтому триангуляция не нужна и рисуется быстрее.
fn fill_poly(
    painter: &Painter,
    center: Pos2,
    size: f32,
    pts: &[(f32, f32)],
    fill: Color32,
    line: Color32,
    a: f32,
) {
    let points: Vec<Pos2> = pts.iter().map(|(x, y)| u(painter, center, size, *x, *y)).collect();
    let w = (size * 0.021).max(0.8);
    painter.add(egui::Shape::convex_polygon(
        points,
        alpha(fill, a),
        Stroke::new(w, alpha(line, a * 0.9)),
    ));
}

// ---------------------------------------------------------------------------
// Набор фигур: контуры, потрейсенные из SVG (Staunton).
// Координаты в коробке фигуры 0..1, низ — 0.905, высота — 0.80.
//
// `*_TRACE` — внешний контур фигуры, используется для эмблем на шашках.
// Внутренние вырезы исходного SVG (прорези, складки) в игре не рисуются:
// на масштабе эмблемы они превращаются в шум, поэтому данных для них нет.
// ---------------------------------------------------------------------------

pub const KING_TRACE: [(f32, f32); 47] = [
    (0.4729, 0.1269), (0.4628, 0.1470), (0.4278, 0.1519), (0.4203, 0.1594), (0.4240, 0.1956),
    (0.4729, 0.2373), (0.4149, 0.3119), (0.4020, 0.3847), (0.3501, 0.3552), (0.3147, 0.3461),
    (0.2578, 0.3456), (0.2053, 0.3618), (0.1728, 0.3883), (0.1422, 0.4345), (0.1330, 0.4742),
    (0.1374, 0.5183), (0.2274, 0.6825), (0.2419, 0.7274), (0.2588, 0.8343), (0.2803, 0.8656),
    (0.3418, 0.8909), (0.4393, 0.9037), (0.5587, 0.9032), (0.6628, 0.8904), (0.7122, 0.8732),
    (0.7400, 0.8459), (0.7705, 0.6983), (0.8612, 0.5304), (0.8675, 0.4932), (0.8602, 0.4360),
    (0.8319, 0.3887), (0.8111, 0.3707), (0.7599, 0.3480), (0.7010, 0.3448), (0.6705, 0.3513),
    (0.6014, 0.3838), (0.5879, 0.3118), (0.5450, 0.2633), (0.5342, 0.2409), (0.5416, 0.2227),
    (0.5755, 0.1950), (0.5781, 0.1565), (0.5379, 0.1473), (0.5241, 0.1165), (0.5107, 0.1068),
    (0.4856, 0.1062), (0.4729, 0.1269),
];

pub const QUEEN_TRACE: [(f32, f32); 77] = [
    (0.4572, 0.1177), (0.4409, 0.1372), (0.4352, 0.1632), (0.4550, 0.2987), (0.4311, 0.4726),
    (0.3737, 0.3200), (0.3668, 0.2732), (0.3669, 0.1871), (0.3567, 0.1644), (0.3383, 0.1476),
    (0.3014, 0.1370), (0.2746, 0.1424), (0.2438, 0.1638), (0.2328, 0.1911), (0.2323, 0.2262),
    (0.2704, 0.2801), (0.2808, 0.3143), (0.2836, 0.4726), (0.2345, 0.4157), (0.2127, 0.3773),
    (0.2039, 0.3393), (0.2044, 0.2713), (0.1796, 0.2318), (0.1519, 0.2171), (0.1207, 0.2193),
    (0.0875, 0.2397), (0.0726, 0.2624), (0.0682, 0.2881), (0.0742, 0.3143), (0.1235, 0.3758),
    (0.1710, 0.5831), (0.2594, 0.7238), (0.2334, 0.8201), (0.2341, 0.8583), (0.2515, 0.8739),
    (0.3083, 0.8926), (0.4067, 0.9030), (0.6325, 0.9006), (0.7357, 0.8812), (0.7604, 0.8666),
    (0.7708, 0.8461), (0.7400, 0.7190), (0.8294, 0.5826), (0.8770, 0.3712), (0.9271, 0.3130),
    (0.9318, 0.2841), (0.9249, 0.2561), (0.9065, 0.2331), (0.8672, 0.2172), (0.8352, 0.2245),
    (0.8060, 0.2488), (0.7934, 0.2723), (0.7975, 0.3353), (0.7905, 0.3686), (0.7593, 0.4224),
    (0.7174, 0.4726), (0.7193, 0.3132), (0.7340, 0.2727), (0.7619, 0.2386), (0.7695, 0.2046),
    (0.7583, 0.1712), (0.7330, 0.1459), (0.6983, 0.1363), (0.6581, 0.1484), (0.6397, 0.1675),
    (0.6342, 0.1879), (0.6322, 0.2871), (0.6233, 0.3310), (0.5677, 0.4712), (0.5455, 0.2976),
    (0.5489, 0.2427), (0.5643, 0.1806), (0.5616, 0.1444), (0.5485, 0.1232), (0.5248, 0.1087),
    (0.4844, 0.1063), (0.4572, 0.1177),
];

pub const ROOK_TRACE: [(f32, f32); 35] = [
    (0.2072, 0.1261), (0.1888, 0.1598), (0.1868, 0.2605), (0.3000, 0.3721), (0.3000, 0.6370),
    (0.1566, 0.7804), (0.1612, 0.8816), (0.1904, 0.8976), (0.3236, 0.9048), (0.7374, 0.9040),
    (0.8289, 0.8911), (0.8431, 0.8682), (0.8433, 0.7804), (0.7075, 0.6446), (0.7075, 0.3721),
    (0.8132, 0.2680), (0.8124, 0.1626), (0.8037, 0.1300), (0.7718, 0.1082), (0.6853, 0.1072),
    (0.6593, 0.1202), (0.6500, 0.1548), (0.6168, 0.1575), (0.6046, 0.1531), (0.5998, 0.1249),
    (0.5848, 0.1111), (0.4608, 0.1057), (0.4156, 0.1146), (0.4029, 0.1531), (0.3792, 0.1578),
    (0.3563, 0.1536), (0.3462, 0.1238), (0.3160, 0.1083), (0.2385, 0.1070), (0.2072, 0.1261),
];

pub const BISHOP_TRACE: [(f32, f32); 52] = [
    (0.4506, 0.1171), (0.4295, 0.1402), (0.4215, 0.1719), (0.4275, 0.2072), (0.4424, 0.2375),
    (0.3870, 0.2685), (0.3093, 0.3402), (0.2858, 0.3765), (0.2738, 0.4257), (0.2831, 0.4900),
    (0.3393, 0.5900), (0.3261, 0.6554), (0.3261, 0.6902), (0.3441, 0.7080), (0.3914, 0.7222),
    (0.3375, 0.7379), (0.1870, 0.7497), (0.1606, 0.7673), (0.1245, 0.8139), (0.1714, 0.8798),
    (0.1997, 0.9032), (0.2523, 0.8864), (0.4238, 0.8573), (0.4582, 0.8450), (0.5010, 0.8177),
    (0.5835, 0.8572), (0.7452, 0.8846), (0.7959, 0.9043), (0.8082, 0.9031), (0.8478, 0.8593),
    (0.8755, 0.8145), (0.8349, 0.7638), (0.8005, 0.7456), (0.6639, 0.7377), (0.6080, 0.7215),
    (0.6589, 0.7064), (0.6806, 0.6859), (0.6595, 0.5878), (0.7009, 0.5247), (0.7222, 0.4740),
    (0.7276, 0.4265), (0.7170, 0.3812), (0.6904, 0.3374), (0.6623, 0.3075), (0.5626, 0.2399),
    (0.5806, 0.1749), (0.5744, 0.1475), (0.5570, 0.1228), (0.5405, 0.1100), (0.5200, 0.1054),
    (0.4799, 0.1071), (0.4506, 0.1171),
];

pub const KNIGHT_TRACE: [(f32, f32); 35] = [
    (0.4300, 0.1342), (0.4061, 0.1633), (0.3265, 0.1310), (0.2558, 0.1237), (0.2565, 0.2110),
    (0.2448, 0.2653), (0.1081, 0.5819), (0.0925, 0.6320), (0.0974, 0.6577), (0.1204, 0.6886),
    (0.1547, 0.7131), (0.2121, 0.7308), (0.2457, 0.7252), (0.2646, 0.7478), (0.2858, 0.7535),
    (0.3038, 0.7393), (0.3933, 0.6254), (0.4448, 0.5912), (0.4801, 0.5783), (0.4546, 0.6418),
    (0.3530, 0.7966), (0.3253, 0.9013), (0.8988, 0.9050), (0.9083, 0.7879), (0.8961, 0.6474),
    (0.8650, 0.5118), (0.8154, 0.3999), (0.7694, 0.3332), (0.6912, 0.2579), (0.6348, 0.2261),
    (0.5434, 0.2020), (0.5143, 0.1457), (0.4844, 0.1141), (0.4616, 0.1054), (0.4300, 0.1342),
];

pub const PAWN_TRACE: [(f32, f32); 33] = [
    (0.4386, 0.1196), (0.4020, 0.1490), (0.3842, 0.1886), (0.3857, 0.2358), (0.4012, 0.2873),
    (0.3446, 0.3286), (0.3256, 0.3604), (0.3151, 0.3974), (0.3140, 0.4360), (0.3233, 0.4730),
    (0.3762, 0.5406), (0.2866, 0.6133), (0.2354, 0.6886), (0.2162, 0.7563), (0.2058, 0.9050),
    (0.7942, 0.9050), (0.7846, 0.7657), (0.7630, 0.6861), (0.7088, 0.6096), (0.6198, 0.5404),
    (0.6531, 0.5068), (0.6716, 0.4766), (0.6841, 0.4431), (0.6867, 0.4109), (0.6642, 0.3444),
    (0.6423, 0.3180), (0.5988, 0.2844), (0.6122, 0.2098), (0.6016, 0.1616), (0.5734, 0.1289),
    (0.5331, 0.1092), (0.4863, 0.1051), (0.4386, 0.1196),
];
/// Рисует шахматную фигуру примитивами: прямоугольники, круги и полигоны.
///
/// Сначала рисуется общая подставка, одинаковая для всех фигур, затем
/// `match` добавляет характерные части. Порядок важен: крупные формы идут
/// первыми, мелкие детали (глаз коня, прорезь слона) — поверх них.
///
/// `a` — общая прозрачность: через неё же рисуется «призрак» фигуры
/// в подсветке возможного хода.
pub fn draw_chess_piece(
    painter: &Painter,
    center: Pos2,
    size: f32,
    kind: Kind,
    side: Side,
    pal: &Palette,
    a: f32,
) {
    let (fill, line) = match side {
        Side::White => (pal.white_fill, pal.white_line),
        Side::Black => (pal.black_fill, pal.black_line),
    };

    // общая база
    fill_rect(painter, center, size, 0.17, 0.815, 0.83, 0.90, 0.02, fill, line, a);
    fill_rect(painter, center, size, 0.245, 0.735, 0.755, 0.825, 0.015, fill, line, a);

    match kind {
        Kind::Pawn => {
            fill_poly(
                painter,
                center,
                size,
                &[(0.37, 0.75), (0.63, 0.75), (0.57, 0.53), (0.43, 0.53)],
                fill,
                line,
                a,
            );
            fill_rect(painter, center, size, 0.37, 0.485, 0.63, 0.555, 0.014, fill, line, a);
            fill_circle(painter, center, size, 0.5, 0.36, 0.13, fill, line, a);
        }
        Kind::Rook => {
            fill_rect(painter, center, size, 0.285, 0.40, 0.715, 0.755, 0.012, fill, line, a);
            fill_rect(painter, center, size, 0.245, 0.30, 0.755, 0.42, 0.01, fill, line, a);
            fill_rect(painter, center, size, 0.245, 0.165, 0.375, 0.31, 0.008, fill, line, a);
            fill_rect(painter, center, size, 0.435, 0.165, 0.565, 0.31, 0.008, fill, line, a);
            fill_rect(painter, center, size, 0.625, 0.165, 0.755, 0.31, 0.008, fill, line, a);
            fill_rect(painter, center, size, 0.455, 0.50, 0.545, 0.615, 0.02, line, line, a * 0.9);
        }
        Kind::Knight => {
            // Классический конь смотрит влево, как на эталонной фигуре.
            fill_poly(
                painter,
                center,
                size,
                &[
                    (0.68, 0.76),
                    (0.34, 0.76),
                    (0.38, 0.58),
                    (0.44, 0.46),
                    (0.56, 0.44),
                    (0.66, 0.58),
                ],
                fill,
                line,
                a,
            );
            fill_poly(
                painter,
                center,
                size,
                &[
                    (0.56, 0.44),
                    (0.54, 0.31),
                    (0.50, 0.24),
                    (0.40, 0.25),
                    (0.31, 0.30),
                    (0.24, 0.37),
                    (0.23, 0.44),
                    (0.30, 0.50),
                    (0.44, 0.50),
                ],
                fill,
                line,
                a,
            );
            fill_poly(
                painter,
                center,
                size,
                &[(0.49, 0.25), (0.51, 0.18), (0.55, 0.26)],
                fill,
                line,
                a,
            );
            // Грива по задней стороне шеи.
            fill_poly(
                painter,
                center,
                size,
                &[
                    (0.66, 0.74),
                    (0.56, 0.46),
                    (0.59, 0.45),
                    (0.67, 0.55),
                    (0.69, 0.72),
                ],
                fill,
                line,
                a,
            );
            // глаз и ноздря
            fill_circle(painter, center, size, 0.405, 0.350, 0.016, line, line, a);
            fill_circle(painter, center, size, 0.265, 0.415, 0.009, line, line, a);
        }
        Kind::Bishop => {
            // Классическая митра: высокий купол, шарик и прорезь.
            fill_poly(
                painter,
                center,
                size,
                &[(0.38, 0.75), (0.62, 0.75), (0.565, 0.55), (0.435, 0.55)],
                fill,
                line,
                a,
            );
            fill_rect(painter, center, size, 0.36, 0.50, 0.64, 0.565, 0.014, fill, line, a);
            fill_poly(
                painter,
                center,
                size,
                &[
                    (0.40, 0.52),
                    (0.42, 0.34),
                    (0.47, 0.20),
                    (0.50, 0.14),
                    (0.53, 0.20),
                    (0.58, 0.34),
                    (0.60, 0.52),
                ],
                fill,
                line,
                a,
            );
            fill_circle(painter, center, size, 0.50, 0.125, 0.028, fill, line, a);
            painter.line_segment(
                [
                    u(painter, center, size, 0.548, 0.30),
                    u(painter, center, size, 0.468, 0.44),
                ],
                Stroke::new((size * 0.022).max(1.0), alpha(line, a * 0.95)),
            );
        }
        Kind::Queen => {
            fill_poly(
                painter,
                center,
                size,
                &[(0.33, 0.75), (0.67, 0.75), (0.60, 0.50), (0.40, 0.50)],
                fill,
                line,
                a,
            );
            fill_rect(painter, center, size, 0.355, 0.455, 0.645, 0.525, 0.014, fill, line, a);
            fill_rect(painter, center, size, 0.33, 0.37, 0.67, 0.47, 0.01, fill, line, a);
            for (i, x) in [0.345f32, 0.422, 0.5, 0.578, 0.655].iter().enumerate() {
                let tip = if i == 2 { 0.185 } else { 0.215 };
                fill_poly(
                    painter,
                    center,
                    size,
                    &[(*x - 0.038, 0.385), (*x + 0.038, 0.385), (*x, tip)],
                    fill,
                    line,
                    a,
                );
                fill_circle(painter, center, size, *x, tip - 0.008, 0.023, fill, line, a);
            }
        }
        Kind::King => {
            fill_poly(
                painter,
                center,
                size,
                &[(0.33, 0.75), (0.67, 0.75), (0.615, 0.48), (0.385, 0.48)],
                fill,
                line,
                a,
            );
            fill_rect(painter, center, size, 0.36, 0.435, 0.64, 0.505, 0.014, fill, line, a);
            fill_rect(painter, center, size, 0.345, 0.345, 0.655, 0.445, 0.01, fill, line, a);
            fill_rect(painter, center, size, 0.462, 0.075, 0.538, 0.355, 0.008, fill, line, a);
            fill_rect(painter, center, size, 0.385, 0.15, 0.615, 0.225, 0.008, fill, line, a);
        }
    }
}

// ---------------------------------------------------------------------------
// Шашки
// ---------------------------------------------------------------------------

/// Полупрозрачный контурный ореол фигуры: показывает, чей сейчас ход.
/// Полупрозрачный контурный ореол фигуры: показывает, чей сейчас ход.
///
/// У шашки ореол — круги, у шахматной фигуры — три прохода её же силуэта
/// с разным масштабом: широкий полупрозрачный, узкий яркий и ещё один
/// средний. Так получается мягкая кромка без размытия по пикселям.
pub fn draw_piece_glow(
    painter: &Painter,
    center: Pos2,
    size: f32,
    kind: Kind,
    side: Side,
    checkers_form: bool,
    color: Color32,
    a: f32,
) {
    if a <= 0.01 {
        return;
    }
    // Тонкая контрастная кромка, чтобы дымка читалась и на близком фоне.
    let rim = match side {
        Side::White => Color32::from_rgb(64, 46, 34),
        Side::Black => Color32::from_rgb(214, 218, 228),
    };
    if checkers_form {
        // У шашки контур — круг: слои дают мягкую дымку и кромку.
        painter.circle_filled(center, size * 0.475, alpha(rim, a * 0.22));
        painter.circle_filled(center, size * 0.40, alpha(color, a));
        painter.circle_filled(center, size * 0.455, alpha(color, a * 0.35));
    } else {
        // У шахматной фигуры контур повторяет её силуэт.
        let pal = Palette {
            accent2: color,
            bg_top: color,
            bg_bottom: color,
            accent: color,
            square_light: color,
            square_dark: color,
            frame: color,
            text: color,
            text_dim: color,
            white_fill: color,
            white_line: color,
            black_fill: color,
            black_line: color,
            danger: color,
        };
        draw_chess_piece(painter, center, size * 1.18, kind, side, &pal, a * 0.22);
        draw_chess_piece(painter, center, size * 1.10, kind, side, &pal, a);
        draw_chess_piece(painter, center, size * 1.16, kind, side, &pal, a * 0.30);
    }
}

/// Шашка: три круга со смещением вверх дают объём.
///
/// Нижний круг — тёмный ободок, средний — тело, верхний — блик. Обводка
/// добавляет второе кольцо, чтобы шашка читалась на клетке близкого тона.
/// Поверх тела по флагам рисуется корона дамки и точка короля.
pub fn draw_checker(
    painter: &Painter,
    center: Pos2,
    size: f32,
    damka: bool,
    royal: bool,
    side: Side,
    pal: &Palette,
    a: f32,
) {
    let (rim, mid, light) = match side {
        Side::White => (
            Color32::from_rgb(139, 107, 69),
            Color32::from_rgb(214, 194, 160),
            Color32::from_rgb(244, 233, 211),
        ),
        Side::Black => (
            Color32::from_rgb(138, 157, 187),
            Color32::from_rgb(37, 45, 63),
            Color32::from_rgb(54, 64, 86),
        ),
    };

    painter.circle_filled(center, 0.355 * size, alpha(rim, a));
    painter.circle_filled(
        Pos2::new(center.x, center.y - 0.008 * size),
        0.332 * size,
        alpha(mid, a),
    );
    painter.circle_filled(
        Pos2::new(center.x, center.y - 0.022 * size),
        0.278 * size,
        alpha(light, a),
    );

    painter.circle_stroke(
        center,
        0.312 * size,
        Stroke::new((size * 0.012).max(1.0), alpha(rim, a * 0.55)),
    );

    if damka {
        draw_damka_crown(painter, center, size, side, a);
    }

    if royal {
        draw_royal_dot(painter, center, size, side, a);
    }

    let _ = pal;
}

/// Цвет метки дамки и короля — красный у обеих сторон.
///
/// Параметр `side` оставлен ради единой сигнатуры: раньше цвет зависел от
/// стороны, но красный читается на обеих заливках и стал общим.
fn checker_mark_color(side: Side) -> Color32 {
    // Корона дамки — красная у обеих сторон.
    let _ = side;
    Color32::from_rgb(214, 54, 54)
}

/// Красное пульсирующее кольцо вокруг шашки-короля.
///
/// В шашках короля можно взять, и это сразу поражение, поэтому его силуэт
/// предупреждающе пульсирует. `t` — время в секундах, задающее фазу.
/// Два кольца — яркое и слабое — дают объёмную пульсацию.
pub fn draw_king_ring(painter: &Painter, center: Pos2, size: f32, a: f32, t: f32) {
    let mark = Color32::from_rgb(214, 54, 54);
    let pulse = 0.5 + 0.5 * (t * 3.4).sin();
    painter.circle_stroke(
        center,
        size * (0.330 + 0.010 * pulse),
        Stroke::new(
            (size * 0.018).max(1.3),
            alpha(mark, a * (0.45 + 0.40 * pulse)),
        ),
    );
    painter.circle_stroke(
        center,
        size * (0.298 + 0.008 * pulse),
        Stroke::new((size * 0.008).max(0.8), alpha(mark, a * (0.15 + 0.20 * pulse))),
    );
}

/// Красное кольцо шашки-короля: такое же, как у дамки, но без короны —
/// корона дамки и метка короля не дублируются.
///
/// Кольцо спокойное, без пульсации: используется там, где анимация
/// отвлекала бы, например на превью в списке партий.
pub fn draw_king_circle(painter: &Painter, center: Pos2, size: f32, side: Side, a: f32) {
    let mark = checker_mark_color(side);
    painter.circle_stroke(
        center,
        0.205 * size,
        Stroke::new((size * 0.022).max(1.3), alpha(mark, a * 0.9)),
    );
}

/// Корона дамки: кольцо и три зубца.
///
/// Рисуется отдельной функцией, потому что её дорисовывают и поверх готовой
/// картинки шашки — когда шашка отрисована не этим модулем.
pub fn draw_damka_crown(painter: &Painter, center: Pos2, size: f32, side: Side, a: f32) {
    let mark = checker_mark_color(side);
    painter.circle_stroke(
        center,
        0.205 * size,
        Stroke::new((size * 0.020).max(1.2), alpha(mark, a * 0.9)),
    );
    // корона из трёх зубцов
    let base = Rect::from_min_max(
        u(painter, center, size, 0.415, 0.525),
        u(painter, center, size, 0.585, 0.565),
    );
    painter.rect_filled(base, 0.0, alpha(mark, a * 0.9));
    for (x0, xt, x1) in [(0.415f32, 0.443, 0.465), (0.475, 0.5, 0.525), (0.535, 0.557, 0.585)] {
        let pts = vec![
            u(painter, center, size, x0, 0.532),
            u(painter, center, size, xt, 0.452),
            u(painter, center, size, x1, 0.532),
        ];
        painter.add(egui::Shape::convex_polygon(
            pts,
            alpha(mark, a * 0.9),
            Stroke::NONE,
        ));
    }
}

/// Маленькая «королевская» точка: короля видно и среди обычных шашек.
///
/// Точка ставится чуть выше центра (y = 0.405), чтобы не пересекаться
/// с кольцом дамки и короной.
pub fn draw_royal_dot(painter: &Painter, center: Pos2, size: f32, side: Side, a: f32) {
    let mark = checker_mark_color(side);
    let dot = u(painter, center, size, 0.5, 0.405);
    painter.circle_filled(dot, size * 0.026, alpha(mark, a * 0.95));
    painter.circle_stroke(
        dot,
        size * 0.045,
        Stroke::new((size * 0.012).max(1.0), alpha(mark, a * 0.8)),
    );
}

// ---------------------------------------------------------------------------
// Текст
// ---------------------------------------------------------------------------

/// Надпись с переводом: строка проходит через каталог i18n.
///
/// Единственная точка, где текст рисуется без межбуквенного интервала:
/// для заголовков с разрядкой есть `spaced_text`.
pub fn text(
    painter: &Painter,
    pos: Pos2,
    anchor: Align2,
    s: impl Into<String>,
    size: f32,
    color: Color32,
) {
    let s = crate::i18n::tr_owned(s.into());
    painter.text(pos, anchor, s, FontId::proportional(size), color);
}

/// Маленькая эмблема фигуры на шашке (кроме пешки): мини-контуры набора.
///
/// Внешний контур масштабируется в 0.92 и центрируется по y = 0.505: трейс
/// занимает полосу 0.105..0.905, и без этой поправки эмблема съезжала бы
/// вверх. У пешки эмблемы нет — её силуэт на шашке не читается.
pub fn draw_checker_icon(
    painter: &Painter,
    center: Pos2,
    size: f32,
    kind: Kind,
    side: Side,
    a: f32,
) {
    if a <= 0.01 || kind == Kind::Pawn {
        return;
    }
    let (fill, line) = if side == Side::White {
        (
            Color32::from_rgb(62, 46, 30),
            Color32::from_rgb(245, 222, 180),
        )
    } else {
        (
            Color32::from_rgb(238, 228, 208),
            Color32::from_rgb(40, 32, 24),
        )
    };
    let trace: &[(f32, f32)] = match kind {
        Kind::King => &KING_TRACE,
        Kind::Queen => &QUEEN_TRACE,
        Kind::Rook => &ROOK_TRACE,
        Kind::Bishop => &BISHOP_TRACE,
        Kind::Knight => &KNIGHT_TRACE,
        Kind::Pawn => &PAWN_TRACE,
    };
    let s = size * 0.62;
    // Трейс занимает y 0.105..0.905, ширина до ~0.86 — центрируем в метке.
    let pts: Vec<Pos2> = trace
        .iter()
        .map(|(x, y)| {
            u(
                painter,
                center,
                s,
                0.5 + (x - 0.5) * 0.92,
                0.5 + (y - 0.505) * 0.92,
            )
        })
        .collect();
    let w = (s * 0.05).max(0.8);
    painter.add(egui::Shape::convex_polygon(
        pts,
        alpha(fill, a),
        Stroke::new(w, alpha(line, a * 0.9)),
    ));
}

