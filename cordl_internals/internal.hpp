#pragma once

#include "config.hpp"
#include "beatsaber-hook/types.hpp"

#include <array>
#include <cstddef>
#include <cstring>
#include <string_view>

namespace UnityEngine {
    class Object;
}

namespace {
namespace cordl_internals {
    /// @brief gets an offset from a given pointer
    template <std::size_t offset>
    CORDL_HIDDEN constexpr inline void** getAtOffset(void* instance) {
        return static_cast<void**>(static_cast<void*>(static_cast<uint8_t*>(instance) + offset));
    }

    /// @brief gets an offset from a given pointer
    template <std::size_t offset>
    CORDL_HIDDEN constexpr inline const void* const* getAtOffset(const void* instance) {
        return static_cast<const void* const*>(static_cast<const void*>(static_cast<const uint8_t*>(instance) + offset));
    }

    /// @brief reads the cachedptr on the given unity object instance
    template<typename T>
    requires(std::is_convertible_v<T, UnityEngine::Object*>)
    CORDL_HIDDEN inline constexpr void* read_cachedptr(T instance) {
        return *static_cast<void**>(getAtOffset<0x10>(static_cast<UnityEngine::Object*>(instance)));
    }

    // if you compile with the define RUNTIME_FIELD_NULL_CHECKS at runtime every field access will be null checked for you, and a c++ exception will be thrown if the instance is null.
    // in case of a unity object, the m_CachedPtr is also checked. Since this can incur some overhead you can also just not define RUNTIME_FIELD_NULL_CHECKS to save performance
    #ifdef CORDL_RUNTIME_FIELD_NULL_CHECKS
        #define CORDL_FIELD_NULL_CHECK(inst) if (!inst) throw ::cordl_internals::NullException(std::string("Field access on nullptr instance, please make sure your instance is not null"))
    #else
        #define CORDL_FIELD_NULL_CHECK(inst)
    #endif

    template<typename T>
    requires(std::is_pointer_v<T>)
    constexpr inline void* convert(T&& inst) { return static_cast<void*>(const_cast<void*>(static_cast<const void*>(inst))); }

    template<::i2c::type_check::wrapper_type T>
    constexpr inline void* convert(T&& inst) { return inst.convert(); }
}
}

namespace {
namespace cordl_internals {
    /// @brief Names a C# array that isn't a `T[]`, such as `T[,]`, to find methods that take one.
    /// The bindings pass these arrays as a System::Object*, which finds a different method or none.
    template<typename T, uint32_t rank>
    struct RankedArray;
}
}

template<typename T, uint32_t rank>
struct CORDL_HIDDEN ::i2c::type_check::no_arg_class<::cordl_internals::RankedArray<T, rank>> {
    static inline Il2CppClass* get() {
        static Il2CppClass* klass = nullptr;
        if (!klass) {
            ::i2c::functions::initialize();
            auto* element_class = no_arg_class<T>::get();
            if (!element_class) return nullptr;
            // bounded, since a T[*] is a different class than a T[], and il2cpp ignores it for the other ranks
            klass = ::i2c::functions::bounded_array_class_get(element_class, rank, true);
        }
        return klass;
    }
};

template<typename T, uint32_t rank>
struct CORDL_HIDDEN ::i2c::type_markers::ref_type_trait<::cordl_internals::RankedArray<T, rank>> {
    static constexpr bool value = true;
};
