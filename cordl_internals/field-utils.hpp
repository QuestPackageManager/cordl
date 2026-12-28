#pragma once

#include "config.hpp"
#include "internal.hpp"
#include "exceptions.hpp"

#include "beatsaber-hook/find.hpp"
#include "beatsaber-hook/members.hpp"

#include <bit>
#include <cstddef>
#include <cstdint>
#include <type_traits>

namespace UnityEngine {
  class Object;
}

namespace {
namespace cordl_internals {

  /// @brief method to find a field info in a klass
  /// @tparam name field name
  /// @tparam klass_resolver method to get the Il2CppClass* on which to get the klass
  template<typename K>
  CORDL_HIDDEN FieldInfo* findField(std::string_view name) {
    auto klass = ::i2c::class_of<K>();
    if (!klass) throw NullException(std::string("Class for field with name: ") + name.data() + " is null!");
    auto field = ::i2c::find_field(klass, name);
    if (!field) throw FieldException(std::string("Could not find field with name: ") + name.data());
    return field;
  }

  /// @brief template for setting a static field on a class
  /// @tparam T field type
  /// @tparam name field name
  /// @tparam K the class on which the field resides
  template<typename T, ::i2c::str_lit name, typename K>
  CORDL_HIDDEN void setStaticField(T&& value) {
    static auto field = findField<K>(name.data);
    ::i2c::functions::field_static_set_value(field, const_cast<void*>(static_cast<void const*>(&value)));
  }

  /// @brief method to set a field that's an il2cpp type
  template<::i2c::type_check::full_class T, ::i2c::str_lit name, typename K>
  CORDL_HIDDEN void setStaticField(T&& value) {
    static auto field = findField<K>(name.data);
    ::i2c::functions::field_static_set_value(field, ::i2c::to_object<false, T>(value));
  }

#pragma region static field getters

  /// @brief template for getting a static field on a class
  /// @tparam T field type
  /// @tparam name field name
  /// @tparam K the class on which the field resides
  template <typename T, ::i2c::str_lit name, typename K>
  [[nodiscard]] CORDL_HIDDEN T getStaticField() {
    static auto field = findField<K>(name.data);
    T val;
    ::i2c::functions::field_static_get_value(field, static_cast<void*>(&val));
    return val;
  }

  /// @brief method to set a field that's a reference type
  template <::i2c::type_check::ref_type T, ::i2c::str_lit name, typename K>
  [[nodiscard]] CORDL_HIDDEN T getStaticField() {
    static auto field = findField<K>(name.data);
    void* val;
    ::i2c::functions::field_static_get_value(field, &val);
    return ::i2c::from_object<T, false>(val);
  }

#pragma endregion // static field getters

  /// @brief sets a field of an object, and tells the garbage collector about the references in it.
  /// Used by the field setters if cordl ran with `--write-barriers`.
  template <typename T> CORDL_HIDDEN void setInstanceField(Il2CppObject* owner, T* pointer, std::type_identity_t<T>& value) {
    if constexpr (::i2c::type_check::ref_type<T>) {
      ::i2c::functions::initialize();
      ::i2c::functions::gc_wbarrier_set_field(owner, static_cast<void**>(static_cast<void*>(pointer)), ::i2c::to_object<false>(value));
    } else {
      *pointer = value;

      if constexpr (std::is_class_v<T> && sizeof(T) >= sizeof(void*)) {
        if constexpr (::i2c::type_check::has_class<T>) {
          static auto* klass = ::i2c::class_of<T>();
          if (klass && klass->size_inited && !klass->has_references) return;
        }
        // il2cpp aligns references, so they can only be in the aligned words of the struct
        ::i2c::functions::initialize();
        auto const begin = std::bit_cast<std::uintptr_t>(pointer);
        for (auto word = (begin + alignof(void*) - 1) & ~(alignof(void*) - 1); word + sizeof(void*) <= begin + sizeof(T); word += sizeof(void*)) {
          auto** slot = std::bit_cast<void**>(word);
          ::i2c::functions::gc_wbarrier_set_field(owner, slot, *slot);
        }
      }
    }
  }
}
} // end anonymous namespace
