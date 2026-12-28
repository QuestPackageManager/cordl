use std::{
    collections::HashSet,
    io::{Cursor, Read},
};

use brocolib::{
    global_metadata::{
        FieldIndex, Il2CppFieldDefinition, Il2CppGenericParameter, Il2CppTypeDefinition,
        MethodIndex, ParameterIndex, TypeDefinitionIndex,
    },
    runtime_metadata::{Il2CppType, Il2CppTypeEnum, TypeData},
};
use itertools::Itertools;
use log::{debug, info, warn};

use crate::{
    Endian,
    data::{
        name_components::NameComponents,
        type_resolver::{ResolvedType, ResolvedTypeData, TypeResolver, TypeUsage},
    },
    generate::{
        cs_attributes,
        cs_members::{CsField, CsGenericArg, CsGenericConstraint},
        type_extensions::{
            GenericParameterExtensions, ParameterDefinitionExtensions, TypeExtentions,
        },
    },
    helpers::cursor::ReadBytesExtensions,
};

use super::{
    cs_members::{
        CSMethodFlags, CsConstructor, CsGenericContainer, CsMethod, CsMethodData, CsParam,
        CsParamFlags, CsProperty, CsValue,
    },
    cs_type_tag::CsTypeTag,
    metadata::CordlMetadata,
    offsets::{self, SizeInfo},
    type_extensions::{MethodDefintionExtensions, TypeDefinitionExtensions, TypeIndexExt},
};

#[derive(Debug, Clone, Default)]
pub struct CsTypeRequirements {
    // Lists both types we forward declare or include
    pub depending_types: HashSet<CsTypeTag>,
}

impl CsTypeRequirements {
    pub fn add_dependency_tag(&mut self, tag: CsTypeTag) {
        self.depending_types.insert(tag);
    }
}

// Represents all of the information necessary for a C++ TYPE!
// A C# type will be TURNED INTO this
#[derive(Debug, Clone)]
pub struct CsType {
    pub self_tag: CsTypeTag,
    pub declaring_ty: Option<CsTypeTag>,

    pub size_info: Option<SizeInfo>,
    pub packing: Option<u8>,

    // Computed by TypeDefinition.full_name()
    // Then fixed for generic types in CppContextCollection::make_generic_from/fill_generic_inst
    // pub cpp_name_components: NameComponents,
    pub cs_name_components: NameComponents,

    pub fields: Vec<CsField>,
    pub methods: Vec<CsMethod>,
    pub properties: Vec<CsProperty>,
    pub constructors: Vec<CsConstructor>,

    pub is_value_type: bool,
    pub is_enum_type: bool,
    pub is_reference_type: bool,
    pub is_compiler_generated: bool,

    pub requirements: CsTypeRequirements,

    pub enum_backing_type: Option<Il2CppTypeEnum>,
    pub parent: Option<ResolvedType>,
    pub interfaces: Vec<ResolvedType>,
    pub generic_container: Option<CsGenericContainer>, // Names of templates e.g T, TKey etc.

    /// contains the array of generic Il2CppType indexes
    ///
    /// for generic instantiation e.g Foo<T> -> Foo<int>
    pub generic_instantiations_args_types: Option<Vec<ResolvedType>>, // GenericArg idx -> Instantiation Arg

    pub is_interface: bool,
    /// Whether C# forbids constructing this class, and a subclass could
    /// still be the concrete one. Static classes are abstract and sealed,
    /// so they are not this. Interfaces are abstract too, but that is
    /// covered by `is_interface`.
    pub is_abstract: bool,
    pub nested_types: HashSet<CsTypeTag>,

    pub attributes: Vec<cs_attributes::CsAttribute>,
}

impl CsType {
    pub fn namespace(&self) -> String {
        self.cs_name_components
            .namespace
            .clone()
            .unwrap_or_default()
    }

    pub fn name(&self) -> &String {
        &self.cs_name_components.name
    }

    pub fn get_tag_tdi(tag: TypeData) -> TypeDefinitionIndex {
        match tag {
            TypeData::TypeDefinitionIndex(tdi) => tdi,
            _ => panic!("Unsupported type: {tag:?}"),
        }
    }

    pub fn make_generic_inst(
        &mut self,
        generic_inst_idx: u32,
        type_resolver: &TypeResolver,
    ) -> Vec<ResolvedType> {
        assert!(generic_inst_idx != u32::MAX);

        let metadata = type_resolver.cordl_metadata;
        let inst = metadata
            .metadata_registration
            .generic_insts
            .get(generic_inst_idx as usize)
            .unwrap();

        let args = inst
            .types
            .iter()
            .map(|t| type_resolver.resolve_type(self, *t, TypeUsage::TypeName, true))
            .collect();

        args
    }
    pub fn add_class_generic_inst(
        &mut self,
        generic_inst: &[usize],
        type_resolver: &TypeResolver,
    ) -> &mut CsType {
        let metadata = type_resolver.cordl_metadata;

        let tdi = self.self_tag.get_tdi();

        // TODO: Come up with a way to avoid this extra call to layout the entire type
        // We really just want to call it once for a given size and then move on
        // Every type should have a valid metadata size, even if it is 0

        self.size_info = Some(offsets::get_size_info(tdi, Some(generic_inst), metadata));

        self.generic_instantiations_args_types = Some(
            generic_inst
                .iter()
                .map(|t| type_resolver.resolve_type(self, *t, TypeUsage::TypeName, true))
                .collect(),
        );

        self
    }

    pub fn make_cs_type(
        metadata: &CordlMetadata,
        tdi: TypeDefinitionIndex,
        tag: CsTypeTag,
    ) -> Option<CsType> {
        // let iface = metadata.interfaces.get(t.interfaces_start);
        // Then, handle interfaces

        // Then, handle methods
        // - This includes constructors
        // inherited methods will be inherited

        let t = &metadata.metadata.global_metadata.type_definitions[tdi];

        // Generics
        // This is a generic type def

        let ns = t.namespace(metadata.metadata);
        let name = t.name(metadata.metadata);
        let full_name = t.full_name(metadata.metadata, false);

        if metadata.blacklisted_types.contains(&tdi) {
            info!("Skipping {full_name} ({tdi:?}) because it's blacklisted");

            return None;
        }

        // all nested types are unnested
        let declaring_ty = t.declaring_type_index.idx_is_valid().then(|| {
            metadata
                .metadata_registration
                .types
                .get(t.declaring_type_index.idx())
                .unwrap()
        });
        let declaring_tag =
            declaring_ty.map(|t| CsTypeTag::from_type_data(t.data, metadata.metadata));

        let cs_name_components = t.get_name_components(metadata.metadata);
        let is_pointer = t.is_reference_type(metadata.metadata);

        // TODO: Come up with a way to avoid this extra call to layout the entire type
        // We really just want to call it once for a given size and then move on
        // Every type should have a valid metadata size, even if it is 0
        let size_info: offsets::SizeInfo = offsets::get_size_info(tdi, None, metadata);

        // best results of cordl are when specified packing is strictly what is used, but experimentation may be required
        let packing = size_info.specified_packing;

        // Modified later for nested types
        let cpptype = CsType {
            self_tag: tag,
            declaring_ty: declaring_tag,

            size_info: Some(size_info),
            packing,

            cs_name_components,

            fields: Default::default(),
            methods: Default::default(),
            properties: Default::default(),
            constructors: Default::default(),

            is_value_type: t.is_value_type(),
            is_enum_type: t.is_enum_type(),
            is_compiler_generated: t.is_compiler_generated(metadata.metadata),
            is_reference_type: is_pointer,
            requirements: Default::default(),

            interfaces: Default::default(),
            parent: Default::default(),

            is_interface: t.is_interface(),
            is_abstract: t.is_abstract() && !t.is_sealed(),
            generic_container: None,

            generic_instantiations_args_types: Default::default(),

            nested_types: Default::default(),
            enum_backing_type: None,
            attributes: cs_attributes::decode_custom_attributes(metadata, tdi, t.token),
        };

        if let Some(parent_index) = metadata.parent_type_index(t) {
            assert!(
                metadata
                    .metadata_registration
                    .types
                    .get(parent_index)
                    .is_some(),
                "NO PARENT! But valid index found: {parent_index}"
            );
        } else if !t.is_interface() && t.full_name(metadata.metadata, true) != "System.Object" {
            info!(
                "Skipping type: {ns}::{name} because it has parent index: {} and is not an interface!",
                t.parent_index.idx()
            );
            return None;
        }

        Some(cpptype)
    }

    pub fn fill_from_il2cpp(&mut self, type_resolver: &TypeResolver) {
        self.make_generics(type_resolver);

        self.make_parents(type_resolver);
        self.make_interfaces(type_resolver);

        self.make_nested_types(type_resolver);
        self.make_fields(type_resolver);
        self.make_properties(type_resolver);
        self.make_methods(type_resolver);

        let metadata = type_resolver.cordl_metadata;
        let tdi = self.self_tag.get_tdi();
        let t = Self::get_type_definition(metadata, tdi);

        // If this is an enum, figure out its backing type
        if let Some(element_type) = t.enum_backing_type(metadata.metadata) {
            self.enum_backing_type = Some(element_type.ty);
        }
    }

    fn make_parameters(
        &mut self,
        method: &brocolib::global_metadata::Il2CppMethodDefinition,
        type_resolver: &TypeResolver,
    ) -> Vec<CsParam> {
        let metadata = type_resolver.cordl_metadata;

        method
            .parameters(metadata.metadata)
            .iter()
            .enumerate()
            .map(|(pi, param)| {
                let param_index = ParameterIndex::new(method.parameter_start.index() + pi as u32);

                self.make_parameter(param, param_index, method.declaring_type, type_resolver)
            })
            .collect()
    }

    fn make_parameter(
        &mut self,
        param: &brocolib::global_metadata::Il2CppParameterDefinition,
        param_index: ParameterIndex,
        declaring_tdi: TypeDefinitionIndex,
        type_resolver: &TypeResolver,
    ) -> CsParam {
        let metadata = type_resolver.cordl_metadata;
        let _tdi = self.self_tag.get_tdi();

        let def_value = Self::param_default_value(metadata, param_index);
        let attributes =
            cs_attributes::decode_custom_attributes(metadata, declaring_tdi, param.token);

        // The resolver uses runtime In/Out flags for readonly references.
        // IsReadOnlyAttribute could cover additional cases, but we intentionally
        // skip that extra per-parameter scan.
        let il2cpp_ty = type_resolver.resolve_type(
            self,
            param.type_index.idx(),
            TypeUsage::Parameter,
            false,
        );
        let flags = il2cpp_ty.get_type(metadata);
        let modifiers = match &il2cpp_ty.data {
            ResolvedTypeData::ByRefConst(_) => CsParamFlags::IN,
            // [In, Out] is a `ref`
            ResolvedTypeData::ByRef(_) if flags.is_param_out() && !flags.is_param_in() => {
                CsParamFlags::OUT
            }
            ResolvedTypeData::ByRef(_) => CsParamFlags::REF,
            _ => CsParamFlags::empty(),
        };

        CsParam {
            name: param.name(metadata.metadata).to_owned(),
            def_value,
            il2cpp_ty,
            modifiers,
            attributes,
        }
    }

    fn make_methods(&mut self, type_resolver: &TypeResolver) {
        let metadata = type_resolver.cordl_metadata;
        let tdi = self.self_tag.get_tdi();
        let t = Self::get_type_definition(metadata, tdi);

        // Then, handle methods
        if t.method_count > 0 {
            // 2 because each method gets a method struct and method decl
            // a constructor will add an additional one for each
            self.methods.reserve(t.method_count as usize + 1);

            // Then, for each method, write it out
            for (i, _method) in t.methods(metadata.metadata).iter().enumerate() {
                let method_index = MethodIndex::new(t.method_start.index() + i as u32);
                self.create_method(method_index, type_resolver, None);
            }
        }
    }

    fn make_fields(&mut self, type_resolver: &TypeResolver) {
        let metadata = type_resolver.cordl_metadata;
        let tdi = self.self_tag.get_tdi();
        let t = Self::get_type_definition(metadata, tdi);

        // if no fields, skip
        if t.field_count == 0 {
            return;
        }

        let field_offsets = &metadata
            .metadata_registration
            .field_offsets
            .as_ref()
            .unwrap()[tdi.index() as usize];

        let mut offsets = Vec::<u32>::new();
        if let Some(sz) = offsets::get_size_of_type_table(metadata, tdi) {
            if sz.instance_size == 0 {
                // At this point we need to compute the offsets
                debug!(
                    "Computing offsets for TDI: {:?}, as it has a size of 0",
                    tdi
                );
            }

            let generic_inst_types = self
                .generic_instantiations_args_types
                .as_ref()
                .map(|v| v.iter().map(|t| t.ty).collect_vec());
            offsets::layout_fields(
                metadata,
                tdi,
                generic_inst_types.as_deref(),
                Some(&mut offsets),
                false,
            );
        }
        let mut offset_iter = offsets.iter();

        fn get_offset<'a>(
            field: &Il2CppFieldDefinition,
            i: usize,
            mut iter: impl Iterator<Item = &'a u32>,
            field_offsets: &[u32],
            metadata: &CordlMetadata<'_>,
            t: &Il2CppTypeDefinition,
        ) -> Option<u32> {
            let f_type = metadata
                .metadata_registration
                .types
                .get(field.type_index.idx())
                .unwrap();
            let f_name = field.name(metadata.metadata);

            match f_type.is_static() || f_type.is_constant() {
                // return u32::MAX for static fields as an "invalid offset" value
                true => None,
                false => Some({
                    // If we have a hotfix offset, use that instead
                    // We can safely assume this always returns None even if we "next" past the end
                    let offset = if let Some(computed_offset) = iter.next() {
                        *computed_offset
                    } else {
                        field_offsets[i]
                    };

                    if offset < metadata.object_size() as u32 {
                        warn!(
                            "Field {f_name} ({offset:x}) of {} is smaller than object size {:x} is value type {}",
                            t.full_name(metadata.metadata, true),
                            metadata.object_size(),
                            t.is_value_type() || t.is_enum_type()
                        );
                    }

                    // TODO: Is the offset supposed to be smaller than object size for fixups?
                    match t.is_value_type() && offset >= metadata.object_size() as u32 {
                        true => {
                            // value type fixup
                            offset - metadata.object_size() as u32
                        }
                        false => offset,
                    }
                }),
            }
        }

        fn get_size(
            field: &Il2CppFieldDefinition,
            gen_args: Option<&Vec<ResolvedType>>,
            metadata: &CordlMetadata<'_>,
        ) -> usize {
            let f_type = metadata
                .metadata_registration
                .types
                .get(field.type_index.idx())
                .unwrap();

            let generic_inst_types: Option<Vec<usize>> =
                gen_args.map(|list| list.iter().map(|t| t.ty).collect_vec());
            let sa = offsets::get_il2cpptype_sa(metadata, f_type, generic_inst_types.as_deref());

            sa.size
        }

        let fields = t
            .fields(metadata.metadata)
            .iter()
            .enumerate()
            .map(|(i, field)| {
                let f_type = metadata
                    .metadata_registration
                    .types
                    .get(field.type_index.idx())
                    .unwrap();

                let field_index = FieldIndex::new(t.field_start.index() + i as u32);
                let f_name = field.name(metadata.metadata);

                let f_offset = get_offset(field, i, &mut offset_iter, field_offsets, metadata, t);

                // calculate / fetch the field size
                let f_size = get_size(field, self.generic_instantiations_args_types.as_ref(), metadata);


                // TODO: Check a flag to look for default values to speed this up
                let def_value = Self::field_default_value(metadata, field_index);

                assert!(def_value.is_none() || (def_value.is_some() && f_type.is_param_optional()));

                let attributes = cs_attributes::decode_custom_attributes(metadata, tdi, field.token);
                let brief_comment = cs_attributes::prefix_with_attributes(
                    &attributes,
                    metadata,
                    format!("Field {f_name}, offset: 0x{:x}, size: 0x{f_size:x}, def value: {def_value:?}", f_offset.unwrap_or(u32::MAX)),
                );

                CsField {
                    name: f_name.to_owned(),
                    field_ty: type_resolver.resolve_type(self, field.type_index.idx(), TypeUsage::Field, true),
                    offset: f_offset,
                    size: f_size,
                    instance: !f_type.is_static() && !f_type.is_constant(),
                    readonly: f_type.is_init_only() || f_type.is_constant(),
                    brief_comment: Some(brief_comment),
                    // RVA-backed static data also has default-value metadata;
                    // only literal fields are C# constants.
                    is_const: f_type.is_constant(),
                    value: def_value,
                    attributes,
                }
            })
            .collect_vec();

        for f in fields {
            self.fields.push(f);
        }
    }

    fn make_generics(&mut self, type_resolver: &TypeResolver) {
        let metadata = type_resolver.cordl_metadata;
        let tdi = self.self_tag.get_tdi();

        let t = &metadata.metadata.global_metadata.type_definitions[tdi];

        let generics = t.generic_container_index.is_valid().then(|| {
            t.generic_container(metadata.metadata)
                .generic_parameters(metadata.metadata)
                .iter()
                .collect_vec()
        });

        let generic_template = generics.as_ref().map(|g| CsGenericContainer {
            args: g
                .iter()
                .map(|arg| CsGenericArg {
                    name: arg.name(metadata.metadata).to_string(),
                    constraints: arg
                        .constraints(metadata.metadata)
                        .iter()
                        .map(|c| {
                            CsGenericConstraint::Resolved(type_resolver.resolve_type(
                                self,
                                c.idx(),
                                TypeUsage::GenericConstraint,
                                true,
                            ))
                        })
                        .chain(special_generic_constraints(arg))
                        .collect_vec(),
                    index: arg.num,
                })
                .collect(),
        });

        self.generic_container = generic_template;
    }

    fn make_parents(&mut self, type_resolver: &TypeResolver) {
        let metadata = type_resolver.cordl_metadata;
        let tdi = self.self_tag.get_tdi();

        let t = &metadata.metadata.global_metadata.type_definitions[tdi];

        let ns = t.namespace(metadata.metadata);
        let name = t.name(metadata.metadata);

        let Some(parent_index) = metadata.parent_type_index(t) else {
            // TYPE_ATTRIBUTE_INTERFACE = 0x00000020
            match t.is_interface() {
                true => {
                    // FIXME: should interfaces have a base type? I don't think they need to
                }
                false => {
                    info!(
                        "Skipping type: {ns}::{name} because it has parent index: {} and is not an interface!",
                        t.parent_index.idx()
                    );
                }
            }
            return;
        };

        let parent_type = metadata
            .metadata_registration
            .types
            .get(parent_index)
            .unwrap_or_else(|| panic!("NO PARENT! But valid index found: {parent_index}"));

        // handle value types and enum types specially
        if !t.is_value_type() || t.is_enum_type() {
            // make sure our parent is intended\
            let is_ref_type = matches!(
                parent_type.ty,
                Il2CppTypeEnum::Class | Il2CppTypeEnum::Genericinst | Il2CppTypeEnum::Object
            );
            assert!(
                is_ref_type,
                "Invalid parent for {ns}::{name}: {parent_type:?}"
            );

            self.parent = Some(type_resolver.resolve_type(
                self,
                parent_index,
                TypeUsage::TypeName,
                true,
            ));
        }
    }

    fn make_interfaces(&mut self, type_resolver: &TypeResolver) {
        let metadata = type_resolver.cordl_metadata;
        let tdi = self.self_tag.get_tdi();
        let t = &metadata.metadata.global_metadata.type_definitions[tdi];

        for &interface_index in t.interfaces(metadata.metadata) {
            let _int_ty = &metadata.metadata_registration.types[interface_index.idx()];

            let resolved = type_resolver.resolve_type(
                self,
                interface_index.idx(),
                TypeUsage::TypeName,
                true,
            );
            self.interfaces.push(resolved);
        }
    }

    fn make_nested_types(&mut self, type_resolver: &TypeResolver) {
        let metadata = type_resolver.cordl_metadata;
        let tdi = self.self_tag.get_tdi();
        let t = &metadata.metadata.global_metadata.type_definitions[tdi];

        if t.nested_type_count == 0 {
            return;
        }

        self.nested_types = t
            .nested_types(metadata.metadata)
            .iter()
            .map(|nested_tdi| {
                let _nested_td = &metadata.metadata.global_metadata.type_definitions[*nested_tdi];

                CsTypeTag::TypeDefinitionIndex(*nested_tdi)
            })
            .collect();
    }

    fn make_properties(&mut self, type_resolver: &TypeResolver) {
        let metadata = type_resolver.cordl_metadata;
        let tdi = self.self_tag.get_tdi();
        let t = Self::get_type_definition(metadata, tdi);

        // Then, handle properties
        if t.property_count == 0 {
            return;
        }

        self.properties.reserve(t.property_count as usize);
        // Then, for each field, write it out
        for prop in t.properties(metadata.metadata) {
            let p_name = prop.name(metadata.metadata);
            let p_setter = (prop.set != u32::MAX).then(|| prop.set_method(t, metadata.metadata));
            let p_getter = (prop.get != u32::MAX).then(|| prop.get_method(t, metadata.metadata));

            let p_type_index = match p_getter {
                Some(g) => g.return_type.idx(),
                // the value comes after the indices
                None => {
                    let parameters = p_setter.unwrap().parameters(metadata.metadata);
                    parameters.last().unwrap().type_index.idx()
                }
            };

            let _p_type = metadata
                .metadata_registration
                .types
                .get(p_type_index)
                .unwrap();

            let _abstr = p_getter.is_some_and(|p| p.is_abstract_method())
                || p_setter.is_some_and(|p| p.is_abstract_method());

            let index = p_getter.is_some_and(|p| p.parameter_count > 0)
                || p_setter.is_some_and(|p| p.parameter_count > 1);

            // Need to include this type
            let prop_ty = type_resolver.resolve_type(self, p_type_index, TypeUsage::Property, true);
            let attributes = cs_attributes::decode_custom_attributes(metadata, tdi, prop.token);
            let brief_comment = cs_attributes::format_attributes(&attributes, metadata);

            self.properties.push(CsProperty {
                name: p_name.to_owned(),
                prop_ty,
                // methods generated in make_methods
                setter: p_setter.map(|m| {
                    (
                        prop.set_method_index(t),
                        m.name(metadata.metadata).to_string(),
                    )
                }),
                getter: p_getter.map(|m| {
                    (
                        prop.get_method_index(t),
                        m.name(metadata.metadata).to_string(),
                    )
                }),
                indexable: index,
                brief_comment,
                instance: !p_getter.or(p_setter).unwrap().is_static_method(),
                attributes,
            });
        }
    }

    pub fn create_method(
        &mut self,
        method_index: MethodIndex,
        type_resolver: &TypeResolver,
        generic_inst: Option<Vec<ResolvedType>>,
    ) {
        let metadata = type_resolver.cordl_metadata;
        let method = &metadata.metadata.global_metadata.methods[method_index];

        // TODO: sanitize method name for c++
        let m_name = method.name(metadata.metadata);
        if m_name == ".cctor" {
            // info!("Skipping {}", m_name);
            return;
        }

        let _m_ret_type = metadata
            .metadata_registration
            .types
            .get(method.return_type.idx())
            .unwrap();

        let m_params_with_def: Vec<CsParam> = self.make_parameters(method, type_resolver);

        let m_params_no_def: Vec<CsParam> = m_params_with_def
            .iter()
            .cloned()
            .map(|mut p| {
                p.def_value = None;
                p
            })
            .collect_vec();

        // TODO: Add template<typename ...> if a generic inst e.g
        // T UnityEngine.Component::GetComponent<T>() -> bs_hook::Il2CppWrapperType UnityEngine.Component::GetComponent()
        let template =
            (method.generic_container_index.is_valid() && generic_inst.is_none()).then(|| {
                let container = method.generic_container(metadata.metadata).unwrap();
                let generics =
                    container
                        .generic_parameters(metadata.metadata)
                        .iter()
                        .map(|param| CsGenericArg {
                            name: param.name(metadata.metadata).to_string(),
                            constraints: param
                                .constraints(metadata.metadata)
                                .iter()
                                .map(|c| {
                                    CsGenericConstraint::Resolved(type_resolver.resolve_type(
                                        self,
                                        c.idx(),
                                        TypeUsage::GenericConstraint,
                                        true,
                                    ))
                                })
                                .chain(special_generic_constraints(param))
                                .collect_vec(),
                            index: param.num,
                        });

                CsGenericContainer {
                    args: generics.collect(),
                }
            });

        let method_calc = metadata.method_calculations.get(&method_index);

        let mut flag = CSMethodFlags::empty();

        if method.is_final_method() {
            flag = flag.union(CSMethodFlags::FINAL);
        }
        if method.is_virtual_method() {
            flag = flag.union(CSMethodFlags::VIRTUAL);
        }
        if method.is_abstract_method() {
            flag = flag.union(CSMethodFlags::ABSTRACT);
        }
        if method.is_static_method() {
            flag = flag.union(CSMethodFlags::STATIC);
        }
        if method.is_special_name() {
            flag = flag.union(CSMethodFlags::SPECIAL_NAME);
        }

        // don't emit method size structs for generic methods
        let is_concrete = !method.is_abstract_method();
        let method_data = CsMethodData {
            addrs: is_concrete.then(|| method_calc.map(|c| c.addrs)).flatten(),
            estimated_size: is_concrete
                .then(|| method_calc.map(|c| c.estimated_size))
                .flatten(),
            slot: (method.slot != u16::MAX).then_some(method.slot),
        };

        let method_attributes =
            cs_attributes::decode_custom_attributes(metadata, method.declaring_type, method.token);
        let method_brief = cs_attributes::prefix_with_attributes(
            &method_attributes,
            metadata,
            format!(
                "Method {m_name}, addr 0x{:x}, size 0x{:x}, virtual {}, abstract: {}, final {}",
                method_calc.map(|m| m.addrs).unwrap_or(u64::MAX),
                method_calc.map(|m| m.estimated_size).unwrap_or(usize::MAX),
                method.is_virtual_method(),
                method.is_abstract_method(),
                method.is_final_method()
            ),
        );

        let method_decl = CsMethod {
            brief: method_brief.into(),
            method_flags: flag,
            method_index,
            name: m_name.to_string(),
            return_type: type_resolver.resolve_type(
                self,
                method.return_type.idx(),
                TypeUsage::ReturnType,
                true,
            ),
            declaring_type: method.declaring_type.into(),
            parameters: m_params_no_def.clone(),
            instance: !method.is_static_method(),
            generic_container: template.clone(),
            method_data,
            generic_instatiation: generic_inst,
            attributes: method_attributes,
        };

        // if type is a generic

        if method.name(metadata.metadata) == ".ctor" {
            let constructor = CsConstructor {
                name: m_name.to_string(),
                parameters: method_decl.parameters.clone(),
                generic_container: method_decl.generic_container.clone(),
                attributes: method_decl.attributes.clone(),
            };

            self.constructors.push(constructor);
        }

        // insert or update existing method
        // this can happen with generic instantiations of methods
        match self
            .methods
            .iter_mut()
            .find(|m| m.method_index == method_index)
        {
            Some(existing_method) => {
                *existing_method = method_decl;
            }
            None => {
                self.methods.push(method_decl);
            }
        }
    }

    fn default_value_blob(
        metadata: &CordlMetadata,
        ty: &Il2CppType,
        data_index: usize,
        _string_quotes: bool,
        _string_as_u16: bool,
    ) -> CsValue {
        let data = &metadata
            .metadata
            .global_metadata
            .field_and_parameter_default_value_data
            .as_vec()[data_index..];

        let mut cursor = Cursor::new(data);

        match ty.ty {
            // shared with custom attribute argument decoding - see CsValue::read_primitive
            Il2CppTypeEnum::Boolean
            | Il2CppTypeEnum::I1
            | Il2CppTypeEnum::I2
            | Il2CppTypeEnum::I4
            | Il2CppTypeEnum::I
            | Il2CppTypeEnum::I8
            | Il2CppTypeEnum::U1
            | Il2CppTypeEnum::U2
            | Il2CppTypeEnum::U4
            | Il2CppTypeEnum::U
            | Il2CppTypeEnum::U8
            | Il2CppTypeEnum::R4
            | Il2CppTypeEnum::R8
            | Il2CppTypeEnum::Char => CsValue::read_primitive(ty.ty, &mut cursor).unwrap(),
            Il2CppTypeEnum::String => {
                let stru16_len = cursor.read_compressed_i32::<Endian>().unwrap();
                if stru16_len == -1 {
                    return CsValue::String("".to_string());
                }

                let mut buf = vec![0u8; stru16_len as usize];

                cursor.read_exact(buf.as_mut_slice()).unwrap();

                let res = String::from_utf8(buf).unwrap().escape_default().to_string();

                CsValue::String(res)
            }
            Il2CppTypeEnum::Genericinst
            | Il2CppTypeEnum::Byref
            | Il2CppTypeEnum::Ptr
            | Il2CppTypeEnum::Array
            | Il2CppTypeEnum::Object
            | Il2CppTypeEnum::Class
            | Il2CppTypeEnum::Valuetype
            | Il2CppTypeEnum::Szarray => {
                // let def = Self::type_default_value(metadata, None, ty);
                // format!("/* TODO: Fix these default values */ {ty:?} */ {def}")
                CsValue::Null
            }

            _ => todo!("Unsupported blob type {:#?}", ty),
        }
    }

    /// Unbox a nullable value type to its underlying type if it is a System.Nullable`1
    /// e.g System.Nullable`1<System.Int32> -> System.Int32
    ///
    /// Based on il2cpp's implementation of `il2cpp::vm::Type::GetUnderlyingType` in `vm/Type.cpp`
    fn unbox_nullable_valuetype<'a>(
        metadata: &'a CordlMetadata,
        ty: &'a Il2CppType,
    ) -> &'a Il2CppType {
        if let Il2CppTypeEnum::Valuetype = ty.ty {
            match ty.data {
                TypeData::TypeDefinitionIndex(tdi) => {
                    let type_def = &metadata.metadata.global_metadata.type_definitions[tdi];

                    // System.Nullable`1
                    if type_def.name(metadata.metadata) == "Nullable`1"
                        && type_def.namespace(metadata.metadata) == "System"
                    {
                        return metadata
                            .metadata_registration
                            .types
                            .get(type_def.byval_type_index.idx())
                            .unwrap();
                    }
                }
                _ => todo!(),
            }
        }

        ty
    }

    pub fn field_default_value(
        metadata: &CordlMetadata,
        field_index: FieldIndex,
    ) -> Option<CsValue> {
        metadata
            .metadata
            .global_metadata
            .field_default_values
            .as_vec()
            .iter()
            .find(|f| f.field_index == field_index)
            .map(|def| {
                let ty: &Il2CppType = metadata
                    .metadata_registration
                    .types
                    .get(def.type_index.idx())
                    .unwrap();

                // get default value for given type
                if !def.data_index.is_valid() {
                    return CsValue::Null;
                }

                Self::default_value_blob(metadata, ty, def.data_index.index() as usize, true, true)
            })
    }
    fn param_default_value(
        metadata: &CordlMetadata,
        parameter_index: ParameterIndex,
    ) -> Option<CsValue> {
        metadata
            .metadata
            .global_metadata
            .parameter_default_values
            .as_vec()
            .iter()
            .find(|p| p.parameter_index == parameter_index)
            .map(|def| {
                let mut ty = metadata
                    .metadata_registration
                    .types
                    .get(def.type_index.idx())
                    .unwrap();

                ty = Self::unbox_nullable_valuetype(metadata, ty);

                // This occurs when the type is `null` or `default(T)` for value types
                if !def.data_index.is_valid() {
                    return CsValue::Null;
                }

                if let Il2CppTypeEnum::Valuetype = ty.ty {
                    match ty.data {
                        TypeData::TypeDefinitionIndex(tdi) => {
                            let type_def = &metadata.metadata.global_metadata.type_definitions[tdi];

                            // System.Nullable`1
                            if type_def.name(metadata.metadata) == "Nullable`1"
                                && type_def.namespace(metadata.metadata) == "System"
                            {
                                ty = metadata
                                    .metadata_registration
                                    .types
                                    .get(type_def.byval_type_index.idx())
                                    .unwrap();
                            }
                        }
                        _ => todo!(),
                    }
                }

                Self::default_value_blob(metadata, ty, def.data_index.index() as usize, true, true)
            })
    }

    pub fn get_type_definition<'a>(
        metadata: &'a CordlMetadata,
        tdi: TypeDefinitionIndex,
    ) -> &'a Il2CppTypeDefinition {
        &metadata.metadata.global_metadata.type_definitions[tdi]
    }
}

/// The constraints of a generic parameter that have no type to point at
/// (`class`/`struct`/`new()`), along with its variance
fn special_generic_constraints(
    param: &Il2CppGenericParameter,
) -> impl Iterator<Item = CsGenericConstraint> {
    let mut constraints = Vec::new();

    if param.has_reference_type_constraint() {
        constraints.push(CsGenericConstraint::Class);
    }
    if param.has_not_nullable_value_type_constraint() {
        constraints.push(CsGenericConstraint::Struct);
    }
    if param.has_default_constructor_constraint() {
        constraints.push(CsGenericConstraint::DefaultConstructor);
    }
    if param.is_covariant() {
        constraints.push(CsGenericConstraint::Covariant);
    }
    if param.is_contravariant() {
        constraints.push(CsGenericConstraint::Contravariant);
    }

    constraints.into_iter()
}
