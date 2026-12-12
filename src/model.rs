//! Language-neutral UML model. Every language front-end produces `Class`es;
//! everything downstream (analysis, layout, rendering) only sees this.

#[derive(Clone, Copy, PartialEq, Eq, Debug, Hash)]
pub enum Visibility {
    Public,
    Protected,
    Private,
    Package,
}

impl Visibility {
    pub fn symbol(self) -> char {
        match self {
            Visibility::Public => '+',
            Visibility::Protected => '#',
            Visibility::Private => '-',
            Visibility::Package => '~',
        }
    }
    pub fn name(self) -> &'static str {
        match self {
            Visibility::Public => "public",
            Visibility::Protected => "protected",
            Visibility::Private => "private",
            Visibility::Package => "package",
        }
    }
}

#[derive(Clone, Copy, PartialEq, Eq, Debug, Hash, Default)]
pub enum Lang {
    #[default]
    Cpp,
    Java,
    Python,
}

impl Lang {
    pub fn name(self) -> &'static str {
        match self {
            Lang::Cpp => "cpp",
            Lang::Java => "java",
            Lang::Python => "python",
        }
    }
}

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Kind {
    Class,
    Struct,
    Interface,
    Enum,
    Union,
    Record,
}

impl Kind {
    pub fn stereotype(self) -> Option<&'static str> {
        match self {
            Kind::Class => None,
            Kind::Struct => Some("struct"),
            Kind::Interface => Some("interface"),
            Kind::Enum => Some("enumeration"),
            Kind::Union => Some("union"),
            Kind::Record => Some("record"),
        }
    }
    pub fn name(self) -> &'static str {
        match self {
            Kind::Class => "class",
            Kind::Struct => "struct",
            Kind::Interface => "interface",
            Kind::Enum => "enum",
            Kind::Union => "union",
            Kind::Record => "record",
        }
    }
}

#[derive(Clone, Debug)]
pub struct Field {
    pub vis: Visibility,
    pub name: String,
    pub ty: String,
    pub is_static: bool,
    /// The owner constructs the value itself (`new Foo()`, `self.x = Foo()`, a C++ value member).
    pub owned: bool,
}

#[derive(Clone, Debug)]
pub struct Param {
    pub ty: String,
    pub name: String,
}

#[derive(Clone, Debug)]
pub struct Method {
    pub vis: Visibility,
    pub name: String,
    pub ret: String,
    pub params: Vec<Param>,
    pub is_static: bool,
    pub is_virtual: bool,
    pub is_pure: bool,
    pub is_const: bool,
    pub is_ctor: bool,
    pub is_dtor: bool,
}

#[derive(Clone, Debug)]
pub struct Base {
    pub name: String,
    pub vis: Visibility,
    pub is_virtual: bool,
    /// Java `implements`: drawn as realization instead of generalization.
    pub realization: bool,
}

#[derive(Clone, Debug)]
pub struct Class {
    /// Simple name, e.g. `Circle`.
    pub name: String,
    /// Fully qualified, e.g. `gfx::Circle` or `gfx::Outer::Inner`.
    pub qname: String,
    pub namespace: String,
    /// Qualified name of the enclosing class, if nested.
    pub parent: Option<String>,
    pub kind: Kind,
    pub lang: Lang,
    pub is_abstract: bool,
    /// Referenced but not defined in the scanned tree (e.g. `std::exception`).
    pub external: bool,
    pub template_params: Vec<String>,
    pub file: String,
    pub line: u32,
    pub bases: Vec<Base>,
    pub fields: Vec<Field>,
    pub methods: Vec<Method>,
    pub enumerators: Vec<String>,
}

impl Class {
    pub fn new(name: &str, qname: &str, kind: Kind) -> Self {
        Class {
            name: name.to_string(),
            qname: qname.to_string(),
            namespace: String::new(),
            parent: None,
            kind,
            lang: Lang::Cpp,
            is_abstract: false,
            external: false,
            template_params: vec![],
            file: String::new(),
            line: 0,
            bases: vec![],
            fields: vec![],
            methods: vec![],
            enumerators: vec![],
        }
    }

    /// Name as shown in the diagram header, with template parameters.
    pub fn display_name(&self) -> String {
        if self.template_params.is_empty() {
            self.name.clone()
        } else {
            format!("{}<{}>", self.name, self.template_params.join(", "))
        }
    }
}

#[derive(Clone, Copy, PartialEq, Eq, Debug, Hash, PartialOrd, Ord)]
pub enum RelKind {
    Inheritance,
    Realization,
    Composition,
    Aggregation,
    Association,
    Dependency,
    Nested,
}

impl RelKind {
    pub const ALL: [RelKind; 7] = [
        RelKind::Inheritance,
        RelKind::Realization,
        RelKind::Composition,
        RelKind::Aggregation,
        RelKind::Association,
        RelKind::Dependency,
        RelKind::Nested,
    ];
    pub fn from_name(s: &str) -> Option<RelKind> {
        RelKind::ALL.into_iter().find(|k| k.name() == s)
    }
    pub fn name(self) -> &'static str {
        match self {
            RelKind::Inheritance => "inheritance",
            RelKind::Realization => "realization",
            RelKind::Composition => "composition",
            RelKind::Aggregation => "aggregation",
            RelKind::Association => "association",
            RelKind::Dependency => "dependency",
            RelKind::Nested => "nested",
        }
    }
}

#[derive(Clone, Debug)]
pub struct Relation {
    /// Indices into `Diagram::classes`. For inheritance, `from` is the derived
    /// class; for composition/aggregation, `from` is the owner.
    pub from: usize,
    pub to: usize,
    pub kind: RelKind,
    pub label: String,
    pub mult: String,
}

#[derive(Default, Debug)]
pub struct Diagram {
    pub classes: Vec<Class>,
    pub relations: Vec<Relation>,
    pub files_scanned: usize,
    pub warnings: Vec<String>,
    /// Which parser produced the model, e.g. `built-in` or `clang 18.1.3`.
    pub backend: String,
    /// Why a requested backend wasn't used (empty normally).
    pub backend_note: String,
}
