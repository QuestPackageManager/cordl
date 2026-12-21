use std::{
    collections::HashSet,
    ops::{Deref, Range},
};

use brocolib::runtime_metadata::Il2CppTypeEnum;
use itertools::Itertools;
use quote::format_ident;

use crate::{
    data::{
        name_components::NameComponents,
        type_resolver::{ResolvedType, ResolvedTypeData, TypeUsage},
    },
    generate::{
        cs_members::{
            CSMethodFlags, CsConstructor, CsField, CsGenericContainer, CsMethod, CsParam,
        },
        cs_type::CsType,
        cs_type_tag::CsTypeTag,
        offsets::{self, SizeInfo},
    },
};

use super::{
    config::RustGenerationConfig,
    rust_dsl, rust_fields,
    rust_members::{
        ConstRustField, MethodKind, RustField, RustGeneric, RustMethod, RustNestedType, RustParam,
        Visibility,
    },
    rust_name_components::RustNameComponents,
    rust_name_resolver::RustNameResolver,
};

#[derive(Clone, Debug, PartialEq, Eq, PartialOrd, Ord, Hash)]

pub enum RustTypeRequirement {
    Implementation(CsTypeTag),
    Definition(CsTypeTag),
}

impl Deref for RustTypeRequirement {
    type Target = CsTypeTag;

    fn deref(&self) -> &Self::Target {
        match self {
            RustTypeRequirement::Implementation(tag) => tag,
            RustTypeRequirement::Definition(tag) => tag,
        }
    }
}

#[derive(Clone, Debug, Default)]
pub struct RustTypeRequirements {
    required_modules: HashSet<String>,
    required_def_types: HashSet<RustTypeRequirement>,
    required_impl_types: HashSet<RustTypeRequirement>,
}

impl RustTypeRequirements {
    pub fn add_module(&mut self, module: &str) {
        self.required_modules.insert(module.to_string());
    }
    pub fn add_def_dependency(&mut self, cs_type_tag: RustTypeRequirement) {
        self.required_def_types.insert(cs_type_tag);
    }
    pub fn add_impl_dependency(&mut self, cs_type_tag: RustTypeRequirement) {
        self.required_impl_types.insert(cs_type_tag);
    }

    pub(crate) fn needs_object_include(&mut self) {
        self.add_module("quest_hook::libil2cpp::Il2CppObject");
    }

    pub(crate) fn needs_array_include(&mut self) {
        self.add_module("quest_hook::libil2cpp::Il2CppArray");
    }

    pub(crate) fn needs_string_include(&mut self) {
        self.add_module("quest_hook::libil2cpp::Il2CppString");
    }

    pub(crate) fn needs_byref_include(&mut self) {
        // todo!()
    }

    pub(crate) fn needs_byref_const_include(&mut self) {
        // todo!()
    }

    pub(crate) fn get_modules(&self) -> &HashSet<String> {
        &self.required_modules
    }
    pub fn get_def_dependencies(&self) -> &HashSet<RustTypeRequirement> {
        &self.required_def_types
    }
    pub fn get_impl_dependencies(&self) -> &HashSet<RustTypeRequirement> {
        &self.required_impl_types
    }
}

#[derive(Clone)]
pub struct Parent {
    pub ty: RustNameComponents,
    /// Where this class's own fields start, if that is inside the parent's
    /// tail padding.
    pub fields_at: Option<u32>,
}

/// Where the fields of a class start, given its first field and the padding
/// of its parent, if they start in that padding. A Rust struct can't place a
/// field in the padding of the one before it, so `cordl_type!` has to know.
fn fields_at(first: &CsField, padding: Range<u32>) -> Option<u32> {
    let start = match first.field_ty.data {
        // The offset is a guess for an open `T`, whose alignment is not known.
        // Start right after the parent's fields and let Rust align it.
        ResolvedTypeData::GenericArg(..) => padding.start,
        _ => first.offset?,
    };
    padding.contains(&start).then_some(start)
}

#[derive(Clone)]
pub struct RustType {
    // TODO: union
    pub fields: Vec<RustField>,
    pub constants: Vec<ConstRustField>,
    pub methods: Vec<RustMethod>,
    /// The interfaces the type implements.
    pub interfaces: Vec<syn::TypePath>,
    pub nested_types: Vec<RustNestedType>,

    pub is_value_type: bool,
    pub is_enum_type: bool,
    pub is_reference_type: bool,
    pub is_interface: bool,

    pub self_tag: CsTypeTag,

    /// Unlocks the entire class, its dependencies and its methods.
    pub impl_feature: String,

    /// Unlocks only the class definition and traits
    pub def_feature: String,

    pub parent: Option<Parent>,
    pub backing_type_enum: Option<RustNameComponents>,

    pub cs_name_components: NameComponents,
    pub rs_name_components: RustNameComponents,
    pub(crate) prefix_comments: Vec<String>,

    pub requirements: RustTypeRequirements,
    /// The `Pack` of a struct, if it moves any field.
    pub packed: Option<u8>,
    pub size_info: Option<SizeInfo>,
    pub is_compiler_generated: bool,
}
fn unique_name(used: &mut HashSet<String>, name: String) -> String {
    if used.insert(name.clone()) {
        return name;
    }
    for suffix in 1.. {
        let candidate = format!("{name}_{suffix}");
        if used.insert(candidate.clone()) {
            return candidate;
        }
    }
    unreachable!()
}

// Reserve New for constructors even when this type has none. Runtime lookup
// always uses the original metadata name, including for overloaded methods.
fn managed_method_name(used: &mut HashSet<String>, managed: &str, rust: String) -> String {
    if managed == "New" {
        unique_name(used, format!("_{rust}"))
    } else {
        rust
    }
}

impl RustType {
    pub(crate) fn make_rust_type(
        tag: CsTypeTag,
        cs_type: &CsType,
        config: &RustGenerationConfig,
    ) -> Self {
        let cs_name_components = &cs_type.cs_name_components;

        let generics = cs_type.generic_container.as_ref().map(|g| {
            g.args
                .iter()
                .map(|arg| RustGeneric {
                    name: arg.name.to_string(),
                    bounds: vec!["__il::Type".to_string()],
                })
                .collect_vec()
        });

        let rs_name_components = RustNameComponents {
            generics,
            is_ptr: cs_type.is_reference_type,
            is_mut: cs_type.is_reference_type,
            ..RustNameComponents::for_definition(cs_name_components, config)
        };

        let feature_impl_class =
            config.feature_impl_class(&cs_name_components.clone().remove_generics().combine_all());

        let feature_def_class = config.feature_def_class(&feature_impl_class);

        RustType {
            fields: Default::default(),
            methods: Default::default(),
            interfaces: Default::default(),
            constants: Default::default(),
            nested_types: Default::default(),

            is_value_type: cs_type.is_value_type,
            is_enum_type: cs_type.is_enum_type,
            is_reference_type: cs_type.is_reference_type,
            is_interface: cs_type.is_interface,
            parent: Default::default(),
            backing_type_enum: Default::default(),

            requirements: RustTypeRequirements::default(),
            impl_feature: feature_impl_class,
            def_feature: feature_def_class,

            self_tag: tag,

            rs_name_components,
            cs_name_components: cs_type.cs_name_components.clone(),
            prefix_comments: vec![],
            packed: None,
            size_info: cs_type.size_info.clone(),
            is_compiler_generated: cs_type.is_compiler_generated,
        }
    }

    pub fn fill(
        &mut self,
        cs_type: CsType,
        name_resolver: &RustNameResolver,
        config: &RustGenerationConfig,
    ) {
        if cs_type.is_interface || cs_type.namespace() == "System" && cs_type.name() == "Object" {
            self.make_object_parent();
        } else {
            self.make_parent(&cs_type, name_resolver);
        }

        self.make_nested_types(&cs_type.nested_types, name_resolver);
        self.make_interfaces(&cs_type.interfaces, name_resolver, config);

        self.make_fields(&cs_type.fields, name_resolver, config);

        self.make_methods(&cs_type.methods, name_resolver, config);

        if self.is_reference_type {
            self.make_ref_constructors(&cs_type.constructors, name_resolver, config);
        }

        // check if any method name matches more than once
        let duplicated_methods = self
            .methods
            .iter()
            .filter(|m| {
                self.methods
                    .iter()
                    .filter(|m2| m2.kind.has_self() == m.kind.has_self() && m2.name == m.name)
                    .count()
                    > 1
            })
            .collect_vec();
        if !duplicated_methods.is_empty() {
            panic!(
                "Duplicate method names found! {} {}",
                self.rs_name_components.combine_all(),
                duplicated_methods.iter().map(|m| &m.name).join(", ")
            );
        }

        if let Some(backing_type) = cs_type.enum_backing_type {
            let backing_ty = RustNameResolver::primitive_to_rust_ty(&backing_type);
            let resolved_ty = RustNameComponents {
                name: backing_ty.to_owned(),
                namespace: None,
                generics: None,
                is_ref: false,
                is_ptr: false,
                is_mut: false,
                ..Default::default()
            };

            self.backing_type_enum = Some(resolved_ty);
        }
    }

    fn make_parent(
        &mut self,
        cs_type: &CsType,
        name_resolver: &RustNameResolver<'_, '_>,
    ) {
        if self.is_value_type || self.is_enum_type {
            return;
        }

        let Some(parent) = &cs_type.parent else { return };
        let padding = offsets::parent_tail_padding(name_resolver.cordl_metadata, parent.ty);
        let first = cs_type.fields.iter().find(|f| f.instance && !f.is_const);
        let fields_at = first.and_then(|first| fields_at(first, padding));
        let ty = name_resolver
            .resolve_name(self, parent, TypeUsage::TypeName, false, true)
            .with_no_prefix();
        self.parent = Some(Parent { ty, fields_at });
    }
    fn make_object_parent(&mut self) {
        if self.is_value_type || self.is_enum_type {
            return;
        }

        let ty = RustNameComponents {
            name: "Il2CppObject".to_string(),
            namespace: Some("__il".to_string()),
            ..Default::default()
        };
        self.parent = Some(Parent { ty, fields_at: None });
    }

    fn make_nested_types(
        &mut self,
        nested_types: &HashSet<CsTypeTag>,
        name_resolver: &RustNameResolver<'_, '_>,
    ) {
        let nested_types = nested_types
            .iter()
            .filter_map(|tag| name_resolver.collection.get_rust_type(*tag))
            .filter(|t| !t.is_compiler_generated)
            .sorted_by(|a, b| a.rs_name_components.name.cmp(&b.rs_name_components.name))
            .map(|rust_type| {
                let mut name = name_resolver
                    .config
                    .name_rs(&rust_type.cs_name_components.name);

                if name == "Target" {
                    // avoid conflict with Deref
                    name = "TargetType".to_string();
                }

                // A nested type also lists the parameters it inherits.
                let inherited = self.generic_names().len();
                RustNestedType {
                    name,
                    generics: rust_type.generic_names().split_off(inherited),
                    target: rust_type.rs_name_components.to_type_path_token(),
                    visibility: match rust_type.is_interface {
                        false => Visibility::Public,
                        true => Visibility::Private,
                    },
                    feature: rust_type.impl_feature.clone(),
                }
            });

        self.nested_types = nested_types.collect();
    }

    fn make_fields(
        &mut self,
        fields: &[CsField],
        name_resolver: &RustNameResolver,
        config: &RustGenerationConfig,
    ) {
        let instance_fields = fields
            .iter()
            .filter(|f| f.instance && !f.is_const)
            .cloned()
            .collect_vec();

        if self.is_value_type && !self.is_enum_type {
            rust_fields::handle_valuetype_fields(self, &instance_fields, name_resolver, config);
        } else {
            rust_fields::handle_referencetype_fields(self, &instance_fields, name_resolver, config);
        }

        rust_fields::handle_const_fields(self, fields, name_resolver, config);

        // for f in fields {
        //     if !f.instance || f.is_const {
        //         continue;
        //     }
        //     let field_type = name_resolver.resolve_name(self, &f.field_ty, TypeUsage::Field, true);

        //     let rust_field = RustField {
        //         name: config.name_rs(&f.name),
        //         field_type: RustItem::NamedType(field_type.combine_all()),
        //         visibility: Visibility::Public,
        //         offset: f.offset.unwrap_or_default(),
        //     };
        //     self.fields.push(rust_field);
        // }
    }

    fn make_interfaces(
        &mut self,
        interfaces: &[ResolvedType],
        name_resolver: &RustNameResolver,
        config: &RustGenerationConfig,
    ) {
        for i in interfaces {
            let interface = name_resolver.resolve_name(self, i, TypeUsage::TypeName, true, false);
            self.interfaces.push(interface.to_type_path_token());
        }
    }

    fn make_ref_constructors(
        &mut self,
        constructors: &[CsConstructor],
        name_resolver: &RustNameResolver<'_, '_>,
        config: &RustGenerationConfig,
    ) {
        let overloaded_method_data = constructors
            .iter()
            .map(|m| (m.name.clone(), m.parameters.as_slice()))
            .collect_vec();

        let mut used = self.methods.iter().map(|m| m.name.clone()).collect();
        for (i, c) in constructors.iter().enumerate() {
            let m_name_rs = self.make_overloaded_name(
                &overloaded_method_data,
                name_resolver,
                ("New".to_string(), c.parameters.as_slice()),
                i,
            );

            let m_name_rs = unique_name(&mut used, m_name_rs);
            let params = self.make_parameters(&c.parameters, name_resolver, config);
            self.methods.push(RustMethod {
                kind: MethodKind::Constructor,
                name: m_name_rs,
                cs_name: ".ctor".to_owned(),
                generics: method_generics(c.generic_container.as_ref()),
                params,
                return_type: None,
            });
        }
    }

    fn make_overloaded_name<'a>(
        &mut self,
        overload_methods: &Vec<(String, &'a [CsParam])>,
        name_resolver: &RustNameResolver<'_, '_>,
        (m_name, m_params): (String, &'a [CsParam]),
        index: usize,
    ) -> String {
        let config = name_resolver.config;

        let mut m_name_rs = config.name_rs(&m_name);
        if overload_methods.len() == 1 {
            return m_name_rs;
        }

        let param_types: Vec<_> = overload_methods
            .iter()
            .map(|(m_name, m_params)| {
                m_params
                    .iter()
                    .map(|p| {
                        name_resolver
                            .resolve_name(self, &p.il2cpp_ty, TypeUsage::Parameter, true, false)
                            .name
                    })
                    .map(|s| config.name_rs(&s))
                    .collect::<Vec<_>>()
            })
            .collect();

        // current name
        let current_param_types = m_params
            .iter()
            .map(|p| {
                name_resolver
                    .resolve_name(self, &p.il2cpp_ty, TypeUsage::Parameter, true, true)
                    .name
            })
            .map(|s| config.name_rs(&s))
            .collect::<Vec<_>>();

        let differing_params: Vec<_> = current_param_types
            .iter()
            .enumerate()
            .filter(|(i, ty)| param_types.iter().any(|types| types.get(*i) != Some(ty)))
            .map(|(_, ty)| ty.clone())
            .collect();

        if !differing_params.is_empty() {
            m_name_rs = format!("{m_name_rs}_{}", differing_params.join("_"));
        } else {
            // fallback
            m_name_rs = format!("{m_name_rs}_{}", current_param_types.join("_"));
        }

        if m_name_rs.chars().last().is_some_and(|s| s.is_numeric()) {
            m_name_rs = format!("{m_name_rs}_{index}");
        } else {
            m_name_rs = format!("{m_name_rs}{index}");
        }
        m_name_rs
    }

    fn make_methods(
        &mut self,
        methods: &[CsMethod],
        name_resolver: &RustNameResolver,
        config: &RustGenerationConfig,
    ) {
        let mut reserved = methods.iter().map(|m| config.name_rs(&m.name)).collect();
        for (_, overload_methods) in methods
            .iter()
            // .filter(|m| m.instance)
            .into_group_map_by(|m| &m.name)
        {
            let overloaded_method_data = overload_methods
                .iter()
                .map(|m| (m.name.clone(), m.parameters.as_slice()))
                .collect_vec();

            for (i, m) in overload_methods.iter().enumerate() {
                let m_name = &m.name;

                let m_name_rs = self.make_overloaded_name(
                    &overloaded_method_data,
                    name_resolver,
                    (m_name.clone(), m.parameters.as_slice()),
                    i,
                );

                let m_name_rs = managed_method_name(&mut reserved, m_name, m_name_rs);

                let m_ret_ty = name_resolver
                    .resolve_name(self, &m.return_type, TypeUsage::ReturnType, true, true)
                    .wrap_by_gc();
                let is_void = m.return_type.data == ResolvedTypeData::Primitive(Il2CppTypeEnum::Void);

                let params = self.make_parameters(&m.parameters, name_resolver, config);
                self.methods.push(RustMethod {
                    kind: self.method_kind(m),
                    name: m_name_rs,
                    cs_name: m_name.clone(),
                    generics: method_generics(m.generic_container.as_ref()),
                    params,
                    return_type: (!is_void).then(|| m_ret_ty.to_type_token()),
                });
            }
        }
    }

    fn method_kind(&self, m: &CsMethod) -> MethodKind {
        if !m.instance {
            return MethodKind::Static;
        }
        // Instance methods declared on an interface, or virtual/abstract (and not final),
        // are resolved against the vtable slot of the *actual* runtime class of `self`,
        // as the concrete override can differ per subclass. Mirrors the C++ backend's
        // `should_resolve_slot` (src/generate/cpp/cpp_type.rs).
        let overridable = m
            .method_flags
            .intersects(CSMethodFlags::VIRTUAL | CSMethodFlags::ABSTRACT)
            && !m.method_flags.contains(CSMethodFlags::FINAL);
        if !self.is_interface && !overridable {
            return MethodKind::Instance;
        }
        let slot = m.method_data.slot.unwrap_or_else(|| {
            panic!(
                "virtual/interface method {} on {} has no vtable slot",
                m.name,
                self.rs_name()
            )
        });
        MethodKind::Virtual { slot }
    }

    fn make_parameters(
        &mut self,
        params: &[CsParam],
        name_resolver: &RustNameResolver<'_, '_>,
        config: &RustGenerationConfig,
    ) -> Vec<RustParam> {
        let mut used = HashSet::new();
        params
            .iter()
            .enumerate()
            .map(|(index, p)| {
                let name = if p.name.trim().is_empty() {
                    format!("arg{index}")
                } else {
                    config.name_rs(&p.name)
                };
                let name = unique_name(&mut used, name);
                let ty = name_resolver
                    .resolve_name(self, &p.il2cpp_ty, TypeUsage::Parameter, true, false)
                    .wrap_by_gc();
                RustParam {
                    name: format_ident!("{name}"),
                    param_type: ty.to_type_token(),
                }
            })
            .collect()
    }

    pub fn name(&self) -> &String {
        &self.cs_name_components.name
    }

    pub fn namespace(&self) -> Option<&str> {
        self.cs_name_components.namespace.as_deref()
    }

    pub fn rs_name(&self) -> &String {
        &self.rs_name_components.name
    }
    pub fn rs_namespace(&self) -> &Option<String> {
        &self.rs_name_components.namespace
    }

    pub fn generic_names(&self) -> Vec<String> {
        self.rs_name_components
            .generics
            .iter()
            .flatten()
            .map(|g| g.name.clone())
            .collect()
    }

    /// `Foo_1<T>`, without the namespace.
    pub fn rs_name_with_generics(&self) -> String {
        format!("{}{}", self.rs_name(), rust_dsl::generics(&self.generic_names()))
    }

    /// The C# namespace and class name `Type::class` looks the class up by.
    pub fn cs_lookup_names(&self) -> (String, String) {
        let namespace = self.cs_name_components.namespace.clone().unwrap_or_default();
        let class_name = self
            .cs_name_components
            .clone()
            .remove_namespace()
            .remove_generics()
            .combine_all();
        (namespace, class_name)
    }
}

fn method_generics(container: Option<&CsGenericContainer>) -> Vec<String> {
    container.map_or_else(Vec::new, |c| c.just_names().cloned().collect())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn glue_caches_generic_lookups_per_instantiation() {
        // A static in a generic function is shared by all instantiations,
        // so the glue must key generic lookups by the closed types.
        for glue in [
            include_str!("../../../cordl_internals_rs/glue/dev.rs"),
            include_str!("../../../cordl_internals_rs/glue/release.rs"),
        ] {
            assert!(glue.contains("cache.lookup(TypeId::of::<(T, G)>()"));
        }
    }

    #[test]
    fn generated_names_can_collide_with_real_names() {
        let mut used = HashSet::new();
        for (name, expected) in [("arg0", "arg0"), ("arg0_1", "arg0_1"), ("arg0", "arg0_2")] {
            assert_eq!(unique_name(&mut used, name.to_owned()), expected);
        }
    }

    #[test]
    fn managed_new_is_always_renamed() {
        let mut methods = HashSet::new();
        assert_eq!(
            managed_method_name(&mut methods, "New", "New".into()),
            "_New"
        );
        assert_eq!(
            managed_method_name(&mut methods, "New", "New_i32_0".into()),
            "_New_i32_0"
        );
        assert_eq!(
            managed_method_name(&mut methods, "New", "New".into()),
            "_New_1"
        );
        assert_eq!(
            managed_method_name(&mut methods, "NewItem", "NewItem".into()),
            "NewItem"
        );
    }
}
